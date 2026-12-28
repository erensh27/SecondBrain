//! Content-addressed attachment storage helpers.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::error::{Result, SecondBrainError};

const COPY_BUFFER_LEN: usize = 64 * 1024;

/// Metadata for a content-addressed blob stored on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlobRef {
    /// Lowercase 64-character SHA-256 hex digest.
    pub sha256: String,
    /// Total blob size in bytes.
    pub size_bytes: u64,
    /// Full path to the blob file on disk.
    pub path: PathBuf,
}

/// Validates that `sha256` is strictly 64 lowercase ASCII hex characters.
///
/// Rejects empty strings, wrong lengths, uppercase hex, path separators, and `..`.
pub fn validate_sha256(sha256: &str) -> Result<()> {
    let bytes = sha256.as_bytes();
    if bytes.len() != 64 {
        return Err(SecondBrainError::InvalidPath(
            "sha256 digest must be exactly 64 lowercase hex characters".to_string(),
        ));
    }
    if !bytes
        .iter()
        .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(SecondBrainError::InvalidPath(
            "sha256 digest must contain only lowercase ASCII hex characters".to_string(),
        ));
    }
    Ok(())
}

/// Computes the sharded blob path `<attachments_dir>/<sha256[0..2]>/<sha256>`.
pub fn blob_path_for(attachments_dir: &Path, sha256: &str) -> Result<PathBuf> {
    validate_sha256(sha256)?;
    Ok(attachments_dir.join(&sha256[0..2]).join(sha256))
}

/// Copies `source_path` into the content-addressed store under `attachments_dir`.
///
/// The source file is opened read-only and is never moved, renamed, or modified.
/// Identical file contents deduplicate to a single blob file on disk.
pub fn copy_to_content_addressed_store(
    attachments_dir: &Path,
    source_path: &Path,
) -> Result<BlobRef> {
    let mut source = File::open(source_path)?;

    fs::create_dir_all(attachments_dir)?;
    let tmp_path = attachments_dir.join(format!(".tmp-{}", Uuid::new_v4()));

    let write_result = (|| -> Result<(String, u64)> {
        let mut tmp_file = File::create(&tmp_path)?;
        let mut hasher = Sha256::new();
        let mut buf = [0u8; COPY_BUFFER_LEN];
        let mut total_bytes = 0u64;

        loop {
            let read = source.read(&mut buf)?;
            if read == 0 {
                break;
            }
            hasher.update(&buf[..read]);
            tmp_file.write_all(&buf[..read])?;
            total_bytes += read as u64;
        }
        tmp_file.flush()?;
        let digest = hasher.finalize();
        Ok((to_lowercase_hex(digest.as_slice()), total_bytes))
    })();

    let (sha256, size_bytes) = match write_result {
        Ok(res) => res,
        Err(err) => {
            let _ = fs::remove_file(&tmp_path);
            return Err(err);
        }
    };

    let final_path = blob_path_for(attachments_dir, &sha256)?;
    if let Some(shard_dir) = final_path.parent() {
        if let Err(err) = fs::create_dir_all(shard_dir) {
            let _ = fs::remove_file(&tmp_path);
            return Err(err.into());
        }
    }

    if final_path.exists() {
        let _ = fs::remove_file(&tmp_path);
    } else if let Err(err) = fs::rename(&tmp_path, &final_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err.into());
    }

    Ok(BlobRef {
        sha256,
        size_bytes,
        path: final_path,
    })
}

/// Removes the blob file at `blob_path` if it exists.
///
/// Returns `Ok(true)` if a file was removed, or `Ok(false)` if it was already absent.
pub fn remove_blob_file(blob_path: &Path) -> Result<bool> {
    if !blob_path.exists() {
        return Ok(false);
    }
    fs::remove_file(blob_path)?;
    Ok(true)
}

fn to_lowercase_hex(bytes: &[u8]) -> String {
    const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX_DIGITS[(b >> 4) as usize] as char);
        out.push(HEX_DIGITS[(b & 0x0f) as usize] as char);
    }
    out
}
