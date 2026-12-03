// Copyright (c) 2026 Timothy Charles Holborn.
// SPDX-License-Identifier: CC-BY-NC-ND-4.0
//! Path security validation for external Ring C worker executables: refuses
//! relative paths, traversal segments, symlinks/reparse points, and world-writable targets.

use std::{
    fmt, fs, io,
    path::{Component, Path, PathBuf},
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorkerPathError {
    RelativePathProhibited(PathBuf),
    PathTraversalProhibited(PathBuf),
    SymlinkOrReparsePointProhibited(PathBuf),
    WorldWritableProhibited(PathBuf),
    NotARegularFile(PathBuf),
    NotADirectory(PathBuf),
    InvalidWorkerFilename(PathBuf),
    NotFound { searched_dirs: Vec<PathBuf> },
    Io { path: PathBuf, kind: io::ErrorKind },
}

impl fmt::Display for WorkerPathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RelativePathProhibited(p) => {
                write!(f, "worker path must be absolute: {}", p.display())
            }
            Self::PathTraversalProhibited(p) => {
                write!(f, "worker path contains traversal segment: {}", p.display())
            }
            Self::SymlinkOrReparsePointProhibited(p) => {
                write!(
                    f,
                    "worker path or ancestor is a symlink/reparse point: {}",
                    p.display()
                )
            }
            Self::WorldWritableProhibited(p) => {
                write!(
                    f,
                    "worker path or parent directory is world-writable: {}",
                    p.display()
                )
            }
            Self::NotARegularFile(p) => {
                write!(f, "worker path is not a regular file: {}", p.display())
            }
            Self::NotADirectory(p) => {
                write!(f, "worker search path is not a directory: {}", p.display())
            }
            Self::InvalidWorkerFilename(p) => {
                write!(f, "unexpected worker executable name: {}", p.display())
            }
            Self::NotFound { searched_dirs } => write!(
                f,
                "neither www-engine-worker nor chora-worker was found across {} search dirs",
                searched_dirs.len()
            ),
            Self::Io { path, kind } => {
                write!(f, "worker path I/O error ({kind:?}) at {}", path.display())
            }
        }
    }
}

impl std::error::Error for WorkerPathError {}

impl WorkerPathError {
    pub fn to_io_error(&self) -> io::Error {
        let kind = match self {
            Self::RelativePathProhibited(_)
            | Self::PathTraversalProhibited(_)
            | Self::InvalidWorkerFilename(_) => io::ErrorKind::InvalidInput,
            Self::SymlinkOrReparsePointProhibited(_) | Self::WorldWritableProhibited(_) => {
                io::ErrorKind::PermissionDenied
            }
            Self::NotARegularFile(_) | Self::NotADirectory(_) => io::ErrorKind::InvalidData,
            Self::NotFound { .. } => io::ErrorKind::NotFound,
            Self::Io { kind, .. } => *kind,
        };
        io::Error::new(kind, self.to_string())
    }
}

pub(crate) fn validate_no_traversal_and_absolute(path: &Path) -> Result<(), WorkerPathError> {
    if path.as_os_str().is_empty() || path.as_os_str().as_encoded_bytes().contains(&0) {
        return Err(WorkerPathError::RelativePathProhibited(path.to_path_buf()));
    }
    if path
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(WorkerPathError::PathTraversalProhibited(path.to_path_buf()));
    }
    if !path.is_absolute() {
        return Err(WorkerPathError::RelativePathProhibited(path.to_path_buf()));
    }
    Ok(())
}

pub(crate) fn is_symlink_or_reparse(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return true;
        }
    }
    false
}

pub(crate) fn check_ancestors_safe(path: &Path) -> Result<(), WorkerPathError> {
    let mut ancestors: Vec<&Path> = path.ancestors().skip(1).collect();
    ancestors.reverse();
    for ancestor in ancestors {
        if ancestor.as_os_str().is_empty() {
            continue;
        }
        let meta = match fs::symlink_metadata(ancestor) {
            Ok(meta) => meta,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(WorkerPathError::Io {
                    path: ancestor.to_path_buf(),
                    kind: error.kind(),
                });
            }
        };
        if is_symlink_or_reparse(&meta) {
            return Err(WorkerPathError::SymlinkOrReparsePointProhibited(
                ancestor.to_path_buf(),
            ));
        }
        if !meta.is_dir() {
            return Err(WorkerPathError::NotADirectory(ancestor.to_path_buf()));
        }
        #[cfg(unix)]
        if is_world_writable_unix(&meta, true) {
            return Err(WorkerPathError::WorldWritableProhibited(
                ancestor.to_path_buf(),
            ));
        }
    }
    Ok(())
}

/// Validates that `path` is absolute, contains no traversal segments, has no symlink/reparse
/// ancestors or target, is a regular file, and is not world-writable.
pub fn validate_secure_worker_executable_path(path: &Path) -> Result<(), WorkerPathError> {
    validate_no_traversal_and_absolute(path)?;
    check_ancestors_safe(path)?;
    let meta = fs::symlink_metadata(path).map_err(|error| WorkerPathError::Io {
        path: path.to_path_buf(),
        kind: error.kind(),
    })?;
    if is_symlink_or_reparse(&meta) {
        return Err(WorkerPathError::SymlinkOrReparsePointProhibited(
            path.to_path_buf(),
        ));
    }
    if !meta.file_type().is_file() {
        return Err(WorkerPathError::NotARegularFile(path.to_path_buf()));
    }
    check_not_world_writable(path, &meta, false)?;
    if let Some(parent) = path.parent() {
        let parent_meta = fs::symlink_metadata(parent).map_err(|error| WorkerPathError::Io {
            path: parent.to_path_buf(),
            kind: error.kind(),
        })?;
        check_not_world_writable(parent, &parent_meta, true)?;
    }
    Ok(())
}

pub(crate) fn validate_secure_search_dir(dir: &Path) -> Result<(), WorkerPathError> {
    validate_no_traversal_and_absolute(dir)?;
    check_ancestors_safe(dir)?;
    let meta = match fs::symlink_metadata(dir) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(WorkerPathError::Io {
                path: dir.to_path_buf(),
                kind: error.kind(),
            });
        }
    };
    if is_symlink_or_reparse(&meta) {
        return Err(WorkerPathError::SymlinkOrReparsePointProhibited(
            dir.to_path_buf(),
        ));
    }
    if !meta.is_dir() {
        return Err(WorkerPathError::NotADirectory(dir.to_path_buf()));
    }
    check_not_world_writable(dir, &meta, true)
}

#[cfg(unix)]
fn is_world_writable_unix(meta: &fs::Metadata, allow_sticky: bool) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let mode = meta.permissions().mode();
    let world_write = (mode & 0o002) != 0;
    let sticky = (mode & 0o1000) != 0;
    world_write && !(allow_sticky && sticky)
}

fn check_not_world_writable(
    path: &Path,
    meta: &fs::Metadata,
    allow_sticky: bool,
) -> Result<(), WorkerPathError> {
    #[cfg(unix)]
    {
        if is_world_writable_unix(meta, allow_sticky) {
            return Err(WorkerPathError::WorldWritableProhibited(path.to_path_buf()));
        }
    }
    #[cfg(windows)]
    {
        let _ = (meta, allow_sticky);
        if crate::windows_acl::is_world_writable_windows(path)? {
            return Err(WorkerPathError::WorldWritableProhibited(path.to_path_buf()));
        }
    }
    #[cfg(not(any(unix, windows)))]
    let _ = (path, meta, allow_sticky);
    Ok(())
}
