// SPDX-License-Identifier: MPL-2.0
//! `hive-delta create`: compares two app folders and writes the patch between them. Files that did not change are
//! left out; a changed file is compressed with the old one as the zstd dictionary, an added one without.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Seek, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, bail};

use crate::format::{self, Build, Entry, FORMAT, Kind, MAX_WINDOW_LOG, Manifest, sha256_bytes, sha256_file};

/// The app folder's build, from `resources/app/product.json`: the display version (`1.153.1.8`, `1.153.1.8-insider`)
/// and the commit.
pub fn read_build(root: &Path) -> anyhow::Result<Build> {
    let product = root.join("resources/app/product.json");
    let bytes = fs::read(&product).with_context(|| format!("reading {}", product.display()))?;
    let product: serde_json::Value = serde_json::from_slice(&bytes).with_context(|| format!("{} is not JSON", product.display()))?;
    let version = product["version"].as_str().context("product.json has no version")?;
    let release = product["release"].as_u64().unwrap_or(0);
    let commit = product["commit"].as_str().filter(|commit| !commit.is_empty()).context("product.json has no commit")?;
    let (numbers, quality) = match version.split_once('-') {
        Some((numbers, quality)) => (numbers, Some(quality)),
        None => (version, None),
    };
    let version = match quality {
        Some(quality) => format!("{numbers}.{release}-{quality}"),
        None => format!("{numbers}.{release}"),
    };
    Ok(Build { version, commit: commit.to_owned() })
}

/// Every file of an app folder under its relative path with forward slashes. The updater's own scratch folders and
/// files (`.hive-old`, `*.hive-new`) are not part of a build.
fn collect_files(root: &Path) -> anyhow::Result<BTreeMap<String, PathBuf>> {
    fn walk(root: &Path, dir: &Path, files: &mut BTreeMap<String, PathBuf>) -> anyhow::Result<()> {
        for entry in fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name == ".hive-old" || name.ends_with(".hive-new") {
                continue;
            }
            let path = entry.path();
            let file_type = entry.file_type()?;
            if file_type.is_dir() {
                walk(root, &path, files)?;
            } else if file_type.is_file() || file_type.is_symlink() {
                let relative = path.strip_prefix(root)?.components().map(|part| part.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
                if format::safe_relative(&relative) {
                    files.insert(relative, path);
                }
            } else {
                bail!("{} is neither a file nor a folder", path.display());
            }
        }
        Ok(())
    }
    let mut files = BTreeMap::new();
    walk(root, root, &mut files)?;
    Ok(files)
}

/// Compresses `new` with `dict` as a raw zstd dictionary, the window wide enough to reach the whole dictionary.
fn compress(new: &[u8], dict: &[u8], level: i32) -> anyhow::Result<Vec<u8>> {
    let total = (dict.len() as u64).saturating_add(new.len() as u64).max(1);
    let window_log = total.next_power_of_two().trailing_zeros().clamp(10, MAX_WINDOW_LOG);
    let mut encoder = zstd::stream::Encoder::with_dictionary(Vec::new(), level, dict)?;
    encoder.window_log(window_log)?;
    encoder.set_pledged_src_size(Some(new.len() as u64))?;
    encoder.write_all(new)?;
    Ok(encoder.finish()?)
}

#[cfg(unix)]
fn file_mode(path: &Path) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).ok().map(|metadata| metadata.permissions().mode() & 0o777)
}

#[cfg(not(unix))]
fn file_mode(_path: &Path) -> Option<u32> {
    None
}

/// Writes the patch from `from`'s app folder to `to`'s into `out`, and answers its manifest. `level` is the zstd
/// level of the file blobs (19 by default in `hive-delta`).
pub fn create_patch(from: &Path, to: &Path, out: &Path, level: i32) -> anyhow::Result<Manifest> {
    let from_build = read_build(from)?;
    let to_build = read_build(to)?;
    if from_build == to_build {
        bail!("{} and {} are the same build ({}); nothing to patch", from.display(), to.display(), to_build.version);
    }
    let old_files = collect_files(from)?;
    let new_files = collect_files(to)?;
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent)?;
    }
    let blobs_path = out.with_extension("blobs.tmp");
    let _ = fs::remove_file(&blobs_path);
    let result = (|| -> anyhow::Result<Manifest> {
        let mut blobs = File::create(&blobs_path).with_context(|| format!("writing {}", blobs_path.display()))?;
        let mut entries = Vec::new();
        let push_blob = |blobs: &mut File, entry: &mut Entry, blob: &[u8]| -> anyhow::Result<()> {
            entry.offset = blobs.stream_position()?;
            entry.length = blob.len() as u64;
            blobs.write_all(blob)?;
            Ok(())
        };
        for (path, new_path) in &new_files {
            let new_mode = file_mode(new_path);
            match old_files.get(path) {
                None => {
                    let new = fs::read(new_path)?;
                    let blob = compress(&new, &[], level)?;
                    let mut entry = Entry { path: path.clone(), kind: Kind::Add, old_sha256: None, sha256: Some(sha256_bytes(&new)), size: new.len() as u64, offset: 0, length: 0, mode: new_mode };
                    push_blob(&mut blobs, &mut entry, &blob)?;
                    entries.push(entry);
                }
                Some(old_path) => {
                    let old = fs::read(old_path)?;
                    let new = fs::read(new_path)?;
                    let old_sha256 = sha256_bytes(&old);
                    let new_sha256 = sha256_bytes(&new);
                    if old_sha256 == new_sha256 {
                        continue;
                    }
                    let blob = compress(&new, &old, level)?;
                    let mut entry = Entry { path: path.clone(), kind: Kind::Patch, old_sha256: Some(old_sha256), sha256: Some(new_sha256), size: new.len() as u64, offset: 0, length: 0, mode: new_mode };
                    push_blob(&mut blobs, &mut entry, &blob)?;
                    entries.push(entry);
                }
            }
        }
        for path in old_files.keys() {
            if !new_files.contains_key(path) {
                entries.push(Entry { path: path.clone(), kind: Kind::Delete, old_sha256: Some(sha256_file(&old_files[path])?), sha256: None, size: 0, offset: 0, length: 0, mode: None });
            }
        }
        blobs.flush()?;
        drop(blobs);
        let manifest = Manifest { format: FORMAT, from: from_build, to: to_build, entries };
        format::write_patch(out, &manifest, &blobs_path)?;
        Ok(manifest)
    })();
    let _ = fs::remove_file(&blobs_path);
    result
}
