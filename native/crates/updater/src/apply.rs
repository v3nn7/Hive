// SPDX-License-Identifier: MPL-2.0
//! Applies a patch to an installed app folder. Every old file is checked against the hash the manifest recorded and
//! every new file is decoded and verified before anything is replaced; the replaced and deleted files move to
//! `.hive-old` first, so a failure while committing puts the install back as it was.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, bail};
use sha2::{Digest, Sha256};

use crate::create;
use crate::format::{self, Entry, Kind, Patch, safe_relative};

const TEMP_SUFFIX: &str = ".hive-new";
const BACKUP_DIR: &str = ".hive-old";
/// Windows holds a file being replaced a moment longer (antivirus, the indexer): retry a rename this many times.
const RENAME_ATTEMPTS: u32 = 25;
const RENAME_DELAY: Duration = Duration::from_millis(100);

#[derive(Debug, PartialEq, Eq)]
pub struct Report {
    pub changed: usize,
    pub added: usize,
    pub deleted: usize,
}

/// What has to move where while committing.
struct Planned<'a> {
    entry: &'a Entry,
    target: PathBuf,
    temp: Option<PathBuf>,
}

fn target_of(install_dir: &Path, relative: &str) -> PathBuf {
    relative.split('/').fold(install_dir.to_path_buf(), |path, part| path.join(part))
}

fn retry_rename(from: &Path, to: &Path, what: &str) -> anyhow::Result<()> {
    let mut last = None;
    for attempt in 0..RENAME_ATTEMPTS {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(error) => {
                last = Some(error);
                if attempt + 1 < RENAME_ATTEMPTS {
                    std::thread::sleep(RENAME_DELAY);
                }
            }
        }
    }
    Err(last.unwrap()).with_context(|| format!("{what}: {} -> {}", from.display(), to.display()))
}

/// Writes the decoded bytes while hashing and counting them.
struct Checked<W: Write> {
    inner: W,
    hasher: Sha256,
    written: u64,
}

impl<W: Write> Write for Checked<W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let written = self.inner.write(bytes)?;
        self.hasher.update(&bytes[..written]);
        self.written += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

/// Decodes the entry's blob with `dict` into `temp` and checks its size and SHA-256 against the manifest.
fn decode(patch: &Patch, entry: &Entry, dict: &[u8], temp: &Path) -> anyhow::Result<()> {
    let file = File::open(&patch.path)?;
    let mut blob = file;
    use std::io::{Seek, SeekFrom};
    blob.seek(SeekFrom::Start(patch.blobs_start + entry.offset))?;
    let blob = std::io::BufReader::new(blob.take(entry.length));
    let mut decoder = zstd::stream::Decoder::with_dictionary(blob, dict).with_context(|| format!("decoding {}", entry.path))?;
    decoder.window_log_max(format::MAX_WINDOW_LOG)?;
    let out = File::create(temp).with_context(|| format!("writing {}", temp.display()))?;
    let mut checked = Checked { inner: std::io::BufWriter::new(out), hasher: Sha256::new(), written: 0 };
    std::io::copy(&mut decoder, &mut checked).with_context(|| format!("decoding {}", entry.path))?;
    checked.inner.flush()?;
    let expected_sha = entry.sha256.as_deref().unwrap_or_default();
    let actual_sha = format::hex(&checked.hasher.finalize());
    if checked.written != entry.size {
        bail!("{} decoded to {} bytes, the patch says {}", entry.path, checked.written, entry.size);
    }
    if actual_sha != expected_sha {
        bail!("{} decoded to SHA-256 {actual_sha}, the patch says {expected_sha}", entry.path);
    }
    Ok(())
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: Option<u32>) -> anyhow::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    if let Some(mode) = mode {
        fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: Option<u32>) -> anyhow::Result<()> {
    Ok(())
}

/// Applies `patch_path` to the app folder `install_dir` (whose `resources/app/product.json` must be the patch's
/// `from` build), checking the patch file's SHA-256 first when `expected_sha256` is given.
pub fn apply(patch_path: &Path, install_dir: &Path, expected_sha256: Option<&str>) -> anyhow::Result<Report> {
    if let Some(expected) = expected_sha256 {
        let actual = format::sha256_file(patch_path)?;
        if !actual.eq_ignore_ascii_case(expected) {
            bail!("{} has SHA-256 {actual}, not the expected {expected}", patch_path.display());
        }
    }
    let patch = Patch::open(patch_path)?;
    let installed = create::read_build(install_dir)?;
    if installed != patch.manifest.from {
        bail!(
            "{} is build {} ({}), but the patch applies to build {} ({})",
            install_dir.display(),
            installed.version,
            installed.commit,
            patch.manifest.from.version,
            patch.manifest.from.commit
        );
    }
    let mut planned: Vec<Planned> = Vec::with_capacity(patch.manifest.entries.len());
    let cleanup_temps = |planned: &[Planned]| {
        for item in planned {
            if let Some(temp) = &item.temp {
                let _ = fs::remove_file(temp);
            }
        }
    };
    // First pass: check every installed file and decode every new one beside its target. Nothing is replaced yet.
    let prepared = (|| -> anyhow::Result<()> {
        for entry in &patch.manifest.entries {
            if !safe_relative(&entry.path) {
                bail!("the patch names an unsafe path {:?}", entry.path);
            }
            let target = target_of(install_dir, &entry.path);
            match entry.kind {
                Kind::Delete => {
                    if !target.is_file() {
                        bail!("{} is to be removed, but it is not an installed file", entry.path);
                    }
                    let actual = format::sha256_file(&target)?;
                    let expected = entry.old_sha256.as_deref().unwrap_or_default();
                    if actual != expected {
                        bail!("the installed {} has SHA-256 {actual}, the patch expects {expected}", entry.path);
                    }
                    planned.push(Planned { entry, target, temp: None });
                }
                Kind::Patch | Kind::Add => {
                    let dict = if entry.kind == Kind::Patch {
                        let old = fs::read(&target).with_context(|| format!("reading the installed {}", entry.path))?;
                        let actual = format::sha256_bytes(&old);
                        let expected = entry.old_sha256.as_deref().unwrap_or_default();
                        if actual != expected {
                            bail!("the installed {} has SHA-256 {actual}, the patch expects {expected}", entry.path);
                        }
                        old
                    } else {
                        if target.exists() {
                            bail!("{} is to be added, but it already exists", entry.path);
                        }
                        Vec::new()
                    };
                    if let Some(parent) = target.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    let file_name = target.file_name().context("a target file name")?.to_string_lossy();
                    let temp = target.with_file_name(format!(".{file_name}{TEMP_SUFFIX}"));
                    let _ = fs::remove_file(&temp);
                    decode(&patch, entry, &dict, &temp)?;
                    set_mode(&temp, entry.mode)?;
                    planned.push(Planned { entry, target, temp: Some(temp) });
                }
            }
        }
        Ok(())
    })();
    if let Err(error) = prepared {
        cleanup_temps(&planned);
        return Err(error);
    }

    // Second pass: move what is replaced or deleted into `.hive-old`, then the new files in. A failure puts back
    // what moved already.
    let backup_root = install_dir.join(BACKUP_DIR);
    let _ = fs::remove_dir_all(&backup_root);
    // Each item this far: where its old file was moved away from (None when the commit made the target exist).
    let mut committed: Vec<(&Planned, PathBuf)> = Vec::with_capacity(planned.len());
    let mut made_targets: Vec<&Planned> = Vec::new();
    let commit = (|| -> anyhow::Result<()> {
        for item in &planned {
            if item.entry.kind == Kind::Add {
                let temp = item.temp.as_ref().expect("an added entry has a decoded temp file");
                retry_rename(temp, &item.target, &format!("moving the new {} in", item.entry.path))?;
                made_targets.push(item);
                continue;
            }
            let backup = target_of(&backup_root, &item.entry.path);
            if let Some(parent) = backup.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::rename(&item.target, &backup).with_context(|| format!("moving the installed {} aside", item.entry.path))?;
            committed.push((item, backup));
            if let Some(temp) = &item.temp {
                retry_rename(temp, &item.target, &format!("moving the new {} in", item.entry.path))?;
                made_targets.push(item);
            }
        }
        Ok(())
    })();
    if let Err(error) = commit {
        let mut rollback_errors = Vec::new();
        for item in made_targets.into_iter().rev() {
            if let Err(rollback) = fs::remove_file(&item.target) {
                rollback_errors.push(format!("{}: {rollback}", item.entry.path));
            }
        }
        for (item, backup) in committed.into_iter().rev() {
            if let Err(rollback) = fs::rename(&backup, &item.target) {
                rollback_errors.push(format!("{}: {rollback}", item.entry.path));
            }
        }
        cleanup_temps(&planned);
        if rollback_errors.is_empty() {
            return Err(error.context("the installed app was put back"));
        }
        bail!("{error:#}; putting the installed app back also failed for {} (the old files are in {})", rollback_errors.join(", "), backup_root.display());
    }
    let _ = fs::remove_dir_all(&backup_root);
    // Folders a delete emptied go away with it.
    for item in &planned {
        if item.entry.kind == Kind::Delete {
            let mut parent = item.target.parent().map(Path::to_path_buf);
            while let Some(dir) = parent {
                if dir == install_dir || !dir.starts_with(install_dir) || fs::remove_dir(&dir).is_err() {
                    break;
                }
                parent = dir.parent().map(Path::to_path_buf);
            }
        }
    }
    Ok(Report { changed: patch.manifest.changed(), added: patch.manifest.added(), deleted: patch.manifest.deleted() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::create::create_patch;
    use crate::format::write_patch;
    use std::sync::atomic::{AtomicU32, Ordering};

    static NEXT: AtomicU32 = AtomicU32::new(0);

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hive-updater-{name}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn app(dir: &Path, version: &str, commit: &str, files: &[(&str, &[u8])]) {
        fs::create_dir_all(dir.join("resources/app")).unwrap();
        fs::write(dir.join("resources/app/product.json"), format!(r#"{{"version":"{version}","release":8,"commit":"{commit}"}}"#)).unwrap();
        for (path, bytes) in files {
            let file = dir.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, bytes).unwrap();
        }
    }

    #[test]
    fn a_patch_rewrites_changed_adds_new_and_removes_deleted_files() {
        let root = scratch("roundtrip");
        let old = root.join("old");
        let new = root.join("new");
        let installed = root.join("installed");
        let patch = root.join("update.hivepatch");
        let big: Vec<u8> = (0..200_000u32).flat_map(|i| i.to_le_bytes()).collect();
        let mut big_new = big.clone();
        big_new[100_000..100_004].copy_from_slice(b"WXYZ");
        app(&old, "1.153.1", "aaaa", &[("hive.exe", &big), ("resources/app/old.txt", b"gone"), ("resources/app/same.txt", b"same")]);
        app(&new, "1.153.1", "bbbb", &[("hive.exe", &big_new), ("resources/app/new.txt", b"added"), ("resources/app/same.txt", b"same")]);
        let manifest = create_patch(&old, &new, &patch, 3).unwrap();
        assert_eq!((manifest.changed(), manifest.added(), manifest.deleted()), (2, 1, 1));
        assert_eq!(manifest.to.version, "1.153.1.8");
        fs::create_dir_all(&installed).unwrap();
        copy_tree(&old, &installed);
        let report = apply(&patch, &installed, Some(&format::sha256_file(&patch).unwrap())).unwrap();
        assert_eq!(report, Report { changed: 2, added: 1, deleted: 1 });
        assert_eq!(fs::read(installed.join("hive.exe")).unwrap(), big_new);
        assert_eq!(fs::read(installed.join("resources/app/new.txt")).unwrap(), b"added");
        assert!(!installed.join("resources/app/old.txt").exists());
        assert!(!installed.join(BACKUP_DIR).exists());
        assert_eq!(create::read_build(&installed).unwrap().commit, "bbbb");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_changed_installed_file_refuses_the_patch_and_changes_nothing() {
        let root = scratch("changed");
        let old = root.join("old");
        let new = root.join("new");
        let installed = root.join("installed");
        let patch = root.join("update.hivepatch");
        app(&old, "1.153.1", "aaaa", &[("hive.exe", b"old exe"), ("resources/app/a.txt", b"a")]);
        app(&new, "1.153.1", "bbbb", &[("hive.exe", b"new exe"), ("resources/app/a.txt", b"a2")]);
        create_patch(&old, &new, &patch, 3).unwrap();
        copy_tree(&old, &installed);
        fs::write(installed.join("resources/app/a.txt"), b"edited by the user").unwrap();
        let error = apply(&patch, &installed, None).unwrap_err().to_string();
        assert!(error.contains("a.txt"), "{error}");
        assert_eq!(fs::read(installed.join("hive.exe")).unwrap(), b"old exe");
        assert_eq!(fs::read(installed.join("resources/app/a.txt")).unwrap(), b"edited by the user");
        assert!(!installed.join(BACKUP_DIR).exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_modified_installed_file_is_not_deleted() {
        let root = scratch("changed-delete");
        let old = root.join("old");
        let new = root.join("new");
        let installed = root.join("installed");
        let patch = root.join("update.hivepatch");
        app(&old, "1.153.1", "aaaa", &[("hive.exe", b"old exe"), ("resources/app/old.txt", b"old")]);
        app(&new, "1.153.1", "bbbb", &[("hive.exe", b"new exe")]);
        create_patch(&old, &new, &patch, 3).unwrap();
        copy_tree(&old, &installed);
        fs::write(installed.join("resources/app/old.txt"), b"edited by the user").unwrap();
        let error = apply(&patch, &installed, None).unwrap_err().to_string();
        assert!(error.contains("old.txt"), "{error}");
        assert_eq!(fs::read(installed.join("resources/app/old.txt")).unwrap(), b"edited by the user");
        assert_eq!(fs::read(installed.join("hive.exe")).unwrap(), b"old exe");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_patch_for_another_build_or_with_another_hash_is_refused() {
        let root = scratch("refuse");
        let old = root.join("old");
        let new = root.join("new");
        let installed = root.join("installed");
        let patch = root.join("update.hivepatch");
        app(&old, "1.153.1", "aaaa", &[("hive.exe", b"old")]);
        app(&new, "1.153.1", "bbbb", &[("hive.exe", b"new")]);
        create_patch(&old, &new, &patch, 3).unwrap();
        copy_tree(&old, &installed);
        assert!(apply(&patch, &installed, Some(&"00".repeat(32))).unwrap_err().to_string().contains("SHA-256"));
        fs::write(installed.join("resources/app/product.json"), br#"{"version":"1.153.1","release":8,"commit":"cccc"}"#).unwrap();
        assert!(apply(&patch, &installed, None).unwrap_err().to_string().contains("applies to build"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_patch_naming_a_path_outside_the_install_is_refused() {
        let root = scratch("traversal");
        let installed = root.join("installed");
        app(&installed, "1.153.1", "aaaa", &[("hive.exe", b"x")]);
        let patch = root.join("evil.hivepatch");
        let manifest = format::Manifest {
            format: format::FORMAT,
            from: create::read_build(&installed).unwrap(),
            to: format::Build { version: "1.153.1.9".into(), commit: "bbbb".into() },
            entries: vec![Entry { path: "../outside.txt".into(), kind: Kind::Add, old_sha256: None, sha256: Some("00".repeat(32)), size: 0, offset: 0, length: 0, mode: None }],
        };
        let blobs = root.join("blobs");
        fs::write(&blobs, b"").unwrap();
        write_patch(&patch, &manifest, &blobs).unwrap();
        assert!(apply(&patch, &installed, None).unwrap_err().to_string().contains("unsafe path"));
        assert!(!root.join("outside.txt").exists());
        let _ = fs::remove_dir_all(&root);
    }

    fn copy_tree(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let target = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                fs::create_dir_all(&target).unwrap();
                copy_tree(&entry.path(), &target);
            } else {
                fs::copy(entry.path(), target).unwrap();
            }
        }
    }
}
