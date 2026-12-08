//! Atomic file writes and size-capped reads shared by core and the GUI.
//!
//! Writes go to a uniquely named temporary file in the destination
//! directory and are renamed over the target, so a crash can never leave
//! a torn file behind. Reads refuse oversized inputs before allocating
//! their contents, keeping editor/history/session paths bounded.

use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::error::HttpcError;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Replace `path` with `contents` atomically.
///
/// The temporary file lives in the same directory as the target (so the
/// rename never crosses a filesystem), uses `create_new` (so it cannot
/// silently follow an existing symlink), and is removed on failure.
pub fn write_atomic(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty());
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "httpc".to_string());
    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp_name = format!(".{file_name}.tmp-{}-{counter}", std::process::id());
    let temp = match parent {
        Some(parent) => parent.join(temp_name),
        None => PathBuf::from(temp_name),
    };

    let result: std::io::Result<()> = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        file.write_all(contents)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temp, path)?;
        // Best-effort directory sync on POSIX so the rename itself
        // survives power loss; Windows has no equivalent directory file.
        #[cfg(unix)]
        if let Some(parent) = parent
            && let Ok(dir) = std::fs::File::open(parent)
        {
            let _ = dir.sync_all();
        }
        Ok(())
    })();

    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

/// Async variant of [`write_atomic`] for request pipelines that run on
/// Tokio worker threads. The same temp-file + rename guarantees apply.
pub async fn write_atomic_async(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    use tokio::io::AsyncWriteExt;

    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty());
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "httpc".to_string());
    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp_name = format!(".{file_name}.tmp-{}-{counter}", std::process::id());
    let temp = match parent {
        Some(parent) => parent.join(temp_name),
        None => PathBuf::from(temp_name),
    };

    let result: std::io::Result<()> = async {
        let mut file = tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .await?;
        file.write_all(contents).await?;
        file.sync_all().await?;
        drop(file);
        tokio::fs::rename(&temp, path).await?;
        // Best-effort directory sync on POSIX so the rename itself
        // survives power loss; Windows has no equivalent directory file.
        #[cfg(unix)]
        if let Some(parent) = parent
            && let Ok(dir) = std::fs::File::open(parent)
        {
            let _ = dir.sync_all();
        }
        Ok(())
    }
    .await;

    if result.is_err() {
        let _ = tokio::fs::remove_file(&temp).await;
    }
    result
}

/// Metadata fingerprint used to detect file changes without reading the
/// contents (editor context caching).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStamp {
    /// Modification time, when the filesystem reports one.
    pub modified: Option<std::time::SystemTime>,
    /// File length in bytes.
    pub len: u64,
}

/// Stamp `path` without reading it.
///
/// `Ok(None)` when the path is missing or is not a regular file —
/// matching `Path::is_file`, which environment discovery uses. Other
/// metadata errors are returned so callers can refuse to cache.
pub fn file_stamp(path: &Path) -> std::io::Result<Option<FileStamp>> {
    match std::fs::metadata(path) {
        Ok(meta) if meta.is_file() => Ok(Some(FileStamp {
            modified: meta.modified().ok(),
            len: meta.len(),
        })),
        Ok(_) => Ok(None),
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(source),
    }
}

/// Why a capped read failed.
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("failed to read {path}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{path} is too large to read ({len} bytes; limit {max} bytes)")]
    TooLarge { path: PathBuf, len: u64, max: u64 },
    #[error("{path} is not valid UTF-8")]
    InvalidUtf8 { path: PathBuf },
}

impl ReadError {
    /// True when the file does not exist (callers often treat this as an
    /// empty/default value rather than an error).
    pub fn is_not_found(&self) -> bool {
        matches!(self, Self::Io { source, .. } if source.kind() == std::io::ErrorKind::NotFound)
    }
}

impl From<ReadError> for HttpcError {
    fn from(error: ReadError) -> Self {
        match error {
            ReadError::Io { path, source } => HttpcError::Io { path, source },
            ReadError::TooLarge { path, len, max } => HttpcError::TooLarge { path, len, max },
            ReadError::InvalidUtf8 { path } => HttpcError::Io {
                path,
                source: std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "file is not valid UTF-8",
                ),
            },
        }
    }
}

/// Read at most `max` bytes. The metadata length is checked before
/// allocating, and the read itself is capped too (a file may grow after
/// the metadata check).
pub fn read_bytes_capped(path: &Path, max: u64) -> Result<Vec<u8>, ReadError> {
    let file = std::fs::File::open(path).map_err(|source| ReadError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let len = file
        .metadata()
        .map_err(|source| ReadError::Io {
            path: path.to_path_buf(),
            source,
        })?
        .len();
    if len > max {
        return Err(ReadError::TooLarge {
            path: path.to_path_buf(),
            len,
            max,
        });
    }

    let mut bytes = Vec::with_capacity(len.min(64 * 1024) as usize);
    file.take(max.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|source| ReadError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    if bytes.len() as u64 > max {
        return Err(ReadError::TooLarge {
            path: path.to_path_buf(),
            len: bytes.len() as u64,
            max,
        });
    }
    Ok(bytes)
}

/// UTF-8 variant of [`read_bytes_capped`].
pub fn read_to_string_capped(path: &Path, max: u64) -> Result<String, ReadError> {
    let bytes = read_bytes_capped(path, max)?;
    String::from_utf8(bytes).map_err(|_| ReadError::InvalidUtf8 {
        path: path.to_path_buf(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;
    use std::fs;

    fn temp_files(dir: &Path) -> Vec<String> {
        fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(".tmp-"))
            .collect()
    }

    #[test]
    fn write_atomic_replaces_existing_and_leaves_no_temp_file() {
        let dir = TempDir::new("fs-io");
        let path = dir.0.join("a.txt");
        fs::write(&path, b"old").unwrap();

        write_atomic(&path, b"new").unwrap();

        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert!(temp_files(&dir.0).is_empty(), "{:?}", temp_files(&dir.0));
    }

    #[test]
    fn write_atomic_creates_a_missing_file() {
        let dir = TempDir::new("fs-io");
        let path = dir.0.join("new.txt");

        write_atomic(&path, "中文".as_bytes()).unwrap();

        assert_eq!(fs::read_to_string(&path).unwrap(), "中文");
    }

    #[test]
    fn write_atomic_reports_a_missing_parent_without_leaving_a_temp_file() {
        let dir = TempDir::new("fs-io");
        let path = dir.0.join("missing").join("a.txt");

        assert!(write_atomic(&path, b"x").is_err());
        assert!(temp_files(&dir.0).is_empty());
    }

    #[test]
    fn capped_read_rejects_oversized_files() {
        let dir = TempDir::new("fs-io");
        let path = dir.0.join("large.txt");
        fs::write(&path, b"0123456789").unwrap();

        match read_bytes_capped(&path, 5) {
            Err(ReadError::TooLarge { len, max, .. }) => {
                assert_eq!(len, 10);
                assert_eq!(max, 5);
            }
            other => panic!("expected TooLarge, got {other:?}"),
        }
    }

    #[test]
    fn capped_read_reports_invalid_utf8() {
        let dir = TempDir::new("fs-io");
        let path = dir.0.join("bad.txt");
        fs::write(&path, [0xff, 0xfe]).unwrap();

        assert!(matches!(
            read_to_string_capped(&path, 10),
            Err(ReadError::InvalidUtf8 { .. })
        ));
    }

    #[test]
    fn capped_read_roundtrips_text() {
        let dir = TempDir::new("fs-io");
        let path = dir.0.join("ok.txt");
        fs::write(&path, "hello 中文").unwrap();

        assert_eq!(read_to_string_capped(&path, 100).unwrap(), "hello 中文");
    }

    #[test]
    fn missing_file_is_identifiable_and_maps_to_io_error() {
        let dir = TempDir::new("fs-io");
        let path = dir.0.join("missing.txt");

        let error = read_to_string_capped(&path, 100).unwrap_err();
        assert!(error.is_not_found());
        assert!(matches!(HttpcError::from(error), HttpcError::Io { .. }));
    }

    #[test]
    fn file_stamp_tracks_content_and_existence() {
        let dir = TempDir::new("fs-io");
        let path = dir.0.join("state.txt");

        assert_eq!(
            file_stamp(&path).unwrap(),
            None,
            "missing files have no stamp"
        );

        fs::write(&path, b"one").unwrap();
        let first = file_stamp(&path).unwrap().expect("file now exists");
        assert_eq!(first.len, 3);

        fs::write(&path, b"three").unwrap();
        let second = file_stamp(&path).unwrap().expect("file still exists");
        assert_eq!(second.len, 5);
        assert_ne!(first, second, "length change must change the stamp");

        fs::create_dir(dir.0.join("sub")).unwrap();
        assert_eq!(
            file_stamp(&dir.0.join("sub")).unwrap(),
            None,
            "directories are not readable files"
        );
    }
}
