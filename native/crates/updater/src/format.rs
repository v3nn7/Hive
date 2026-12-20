// SPDX-License-Identifier: MPL-2.0
//! The patch container: a header, a JSON manifest and the compressed file blobs. Each changed file's blob is the
//! new file compressed with the installed (old) file as a raw zstd content dictionary, zstd's `--patch-from` mode:
//! decompressing it needs the old file, and its SHA-256 in the manifest pins which one.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Eight bytes that start every patch (`HIVEUPD` + NUL).
pub const MAGIC: &[u8; 8] = b"HIVEUPD\0";
/// The container version; a patch of another one is refused.
pub const FORMAT: u32 = 1;
/// Magic (8), format (4 LE), manifest length (4 LE).
pub const HEADER_LEN: u64 = 16;
/// zstd's largest window the updater accepts (128 MiB): enough for the biggest shipped binary and bounded memory.
pub const MAX_WINDOW_LOG: u32 = 27;

/// A build of the app: the version users see (`1.153.1.8`, `1.153.1.8-insider`) and the commit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Build {
    pub version: String,
    pub commit: String,
}

/// What happens to a file of the installed folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// The file exists and changes: apply the blob with the old file as dictionary.
    Patch,
    /// The file is new: decompress the blob without a dictionary.
    Add,
    /// The file is gone in the new build.
    Delete,
}

/// One file of the patch. `path` is relative to the app folder, with forward slashes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub path: String,
    pub kind: Kind,
    /// SHA-256 of the installed file the blob applies to (`Patch`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_sha256: Option<String>,
    /// SHA-256 of the new file (`Patch`, `Add`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// Size of the new file.
    #[serde(default)]
    pub size: u64,
    /// Blob offset from the start of the blob section.
    #[serde(default)]
    pub offset: u64,
    #[serde(default)]
    pub length: u64,
    /// Unix permission bits of the new file, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub format: u32,
    pub from: Build,
    pub to: Build,
    pub entries: Vec<Entry>,
}

impl Manifest {
    pub fn changed(&self) -> usize {
        self.entries.iter().filter(|entry| entry.kind == Kind::Patch).count()
    }

    pub fn added(&self) -> usize {
        self.entries.iter().filter(|entry| entry.kind == Kind::Add).count()
    }

    pub fn deleted(&self) -> usize {
        self.entries.iter().filter(|entry| entry.kind == Kind::Delete).count()
    }
}

/// A patch file opened for reading: the manifest and where the blobs start.
pub struct Patch {
    pub path: PathBuf,
    pub manifest: Manifest,
    pub blobs_start: u64,
}

impl Patch {
    pub fn open(path: &Path) -> anyhow::Result<Patch> {
        let mut file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
        let total = file.metadata()?.len();
        if total < HEADER_LEN {
            bail!("{} is not a Hive update patch (too short)", path.display());
        }
        let mut header = [0u8; HEADER_LEN as usize];
        file.read_exact(&mut header)?;
        if &header[..8] != MAGIC {
            bail!("{} is not a Hive update patch", path.display());
        }
        let format = u32::from_le_bytes(header[8..12].try_into().unwrap());
        if format != FORMAT {
            bail!("{} is a format {format} patch; this updater reads format {FORMAT}", path.display());
        }
        let manifest_len = u32::from_le_bytes(header[12..16].try_into().unwrap()) as u64;
        if manifest_len > total - HEADER_LEN {
            bail!("{} is truncated: its manifest ends past the file", path.display());
        }
        let mut bytes = vec![0u8; manifest_len as usize];
        file.read_exact(&mut bytes)?;
        let manifest: Manifest = serde_json::from_slice(&bytes).with_context(|| format!("the manifest of {} is not valid", path.display()))?;
        if manifest.format != FORMAT {
            bail!("{}: the manifest is format {}, the container {FORMAT}", path.display(), manifest.format);
        }
        let blobs_start = HEADER_LEN + manifest_len;
        let blobs_len = total - blobs_start;
        for entry in &manifest.entries {
            if !safe_relative(&entry.path) {
                bail!("{}: the patch names an unsafe path {:?}", path.display(), entry.path);
            }
            if entry.kind == Kind::Delete {
                continue;
            }
            if matches!(entry.kind, Kind::Patch | Kind::Delete) && entry.old_sha256.is_none() {
                bail!("{}: {} has no old hash to check the installed file against", path.display(), entry.path);
            }
            if entry.sha256.is_none() {
                bail!("{}: {} has no hash for the new file", path.display(), entry.path);
            }
            match entry.offset.checked_add(entry.length) {
                Some(end) if end <= blobs_len => {}
                _ => bail!("{}: the blob of {} lies outside the file", path.display(), entry.path),
            }
        }
        Ok(Patch { path: path.to_path_buf(), manifest, blobs_start })
    }

    /// The blob bytes of a `Patch` or `Add` entry.
    pub fn read_blob(&self, entry: &Entry) -> anyhow::Result<Vec<u8>> {
        let mut file = File::open(&self.path)?;
        file.seek(SeekFrom::Start(self.blobs_start + entry.offset))?;
        let mut blob = vec![0u8; entry.length as usize];
        file.read_exact(&mut blob)?;
        Ok(blob)
    }
}

/// Writes the container: header, manifest, then the blobs file copied after it.
pub fn write_patch(out: &Path, manifest: &Manifest, blobs: &Path) -> anyhow::Result<()> {
    let manifest = serde_json::to_vec(manifest)?;
    let mut file = File::create(out).with_context(|| format!("writing {}", out.display()))?;
    let manifest_len = u32::try_from(manifest.len()).context("the patch manifest is over 4 GiB")?;
    let mut header = Vec::with_capacity(HEADER_LEN as usize);
    header.extend_from_slice(MAGIC);
    header.extend_from_slice(&FORMAT.to_le_bytes());
    header.extend_from_slice(&manifest_len.to_le_bytes());
    file.write_all(&header)?;
    file.write_all(&manifest)?;
    let mut source = File::open(blobs)?;
    std::io::copy(&mut source, &mut file)?;
    file.flush()?;
    Ok(())
}

/// Whether `path` is a relative path of plain components: no root, drive, `..`, `.`, backslash or NUL.
pub fn safe_relative(path: &str) -> bool {
    if path.is_empty() || path.starts_with('/') || path.contains('\\') || path.contains('\0') || path.contains(':') {
        return false;
    }
    path.split('/').all(|part| !part.is_empty() && part != "." && part != "..")
}

pub fn sha256_file(path: &Path) -> anyhow::Result<String> {
    let mut file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex(&hasher.finalize()))
}

pub fn sha256_bytes(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex(&hasher.finalize())
}

pub fn hex(digest: &[u8]) -> String {
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_relative_paths_are_safe_and_others_are_not() {
        for path in ["hive.exe", "resources/app/product.json", "resources/app/updater/hive-updater.exe"] {
            assert!(safe_relative(path), "{path}");
        }
        for path in ["", "/etc/passwd", "../hive.exe", "a/../b", "a/./b", "a//b", "C:/hive.exe", "a\\b", "a:b", "a\0b", "a/"] {
            assert!(!safe_relative(path), "{path}");
        }
    }
}
