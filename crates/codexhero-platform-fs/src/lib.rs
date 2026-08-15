//! Atomic compare-and-swap for configuration files.
//!
//! Safety invariant: a successful replacement retains the displaced old file until its digest
//! equals the expected digest. A mismatch is swapped back. If swap-back fails, the displaced file
//! remains beside the target as recovery evidence and `NeedsAttention` is returned.

use sha2::{Digest, Sha256};
#[cfg(target_os = "macos")]
use std::ffi::CString;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

#[derive(Debug, thiserror::Error)]
pub enum ReplaceError {
    #[error("external conflict")]
    ExternalConflict,
    #[error("replacement needs attention; displaced file retained at {0}")]
    NeedsAttention(PathBuf),
    #[error("platform replacement unavailable")]
    Unavailable,
    #[cfg(target_os = "windows")]
    #[error("Windows filesystem operation failed with error {0}")]
    Windows(u32),
}

/// Stable Windows file identity read from an opened filesystem handle.
///
/// Keeping this Win32-specific operation in the platform crate lets the core crate remain
/// `unsafe`-free while still detecting directory replacement between transaction phases.
#[cfg(target_os = "windows")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowsFileIdentity {
    pub volume_serial_number: u32,
    pub file_index: u64,
}

/// Opens `path` without following a final reparse point and returns its stable NTFS identity.
///
/// The handle deliberately omits `FILE_SHARE_DELETE` while the identity is sampled so the entry
/// cannot be renamed or replaced during the Win32 metadata call. Reparse points are rejected.
#[cfg(target_os = "windows")]
pub fn windows_file_identity(path: &Path) -> Result<WindowsFileIdentity, ReplaceError> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
        GetFileInformationByHandle,
    };

    let file = fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|_| ReplaceError::Unavailable)?;
    let mut information = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: `file` owns a live handle and `information` points to a writable structure of the
    // exact type required by GetFileInformationByHandle for the duration of the call.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut information) } == 0 {
        return Err(ReplaceError::Unavailable);
    }
    if information.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(ReplaceError::Unavailable);
    }
    Ok(WindowsFileIdentity {
        volume_serial_number: information.dwVolumeSerialNumber,
        file_index: (u64::from(information.nFileIndexHigh) << 32)
            | u64::from(information.nFileIndexLow),
    })
}

fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn staged_replacement(parent: &Path, bytes: &[u8]) -> Result<PathBuf, ReplaceError> {
    let mut replacement = NamedTempFile::new_in(parent).map_err(|_| ReplaceError::Unavailable)?;
    replacement
        .write_all(bytes)
        .map_err(|_| ReplaceError::Unavailable)?;
    replacement
        .as_file()
        .sync_all()
        .map_err(|_| ReplaceError::Unavailable)?;
    let (file, path) = replacement.keep().map_err(|_| ReplaceError::Unavailable)?;
    drop(file);
    Ok(path)
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn vacant_unique_path(parent: &Path) -> Result<PathBuf, ReplaceError> {
    let reservation = NamedTempFile::new_in(parent).map_err(|_| ReplaceError::Unavailable)?;
    let path = reservation.path().to_path_buf();
    reservation.close().map_err(|_| ReplaceError::Unavailable)?;
    Ok(path)
}

pub fn replace_if_unchanged(
    path: &Path,
    bytes: &[u8],
    expected: Option<&str>,
) -> Result<(), ReplaceError> {
    #[cfg(target_os = "macos")]
    return macos_replace(path, bytes, expected);
    #[cfg(target_os = "windows")]
    return windows_replace(path, bytes, expected);
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (path, bytes, expected);
        Err(ReplaceError::Unavailable)
    }
}

/// Atomically removes `path` only when the displaced file has `expected` content.
///
/// On a digest mismatch the displaced file is moved back without overwriting a concurrent
/// creator. If that compensation is impossible, the displaced file is retained as evidence.
pub fn delete_if_unchanged(path: &Path, expected: &str) -> Result<(), ReplaceError> {
    #[cfg(target_os = "macos")]
    return macos_delete(path, expected, || {});
    #[cfg(target_os = "windows")]
    return windows_delete(path, expected, || {});
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (path, expected);
        Err(ReplaceError::Unavailable)
    }
}

#[cfg(target_os = "macos")]
fn macos_replace(path: &Path, bytes: &[u8], expected: Option<&str>) -> Result<(), ReplaceError> {
    use std::os::unix::ffi::OsStrExt;
    const RENAME_SWAP: u32 = 0x0000_0002;
    const RENAME_EXCL: u32 = 0x0000_0004;
    unsafe extern "C" {
        fn renameatx_np(fromfd: i32, from: *const i8, tofd: i32, to: *const i8, flags: u32) -> i32;
    }
    let parent = path.parent().ok_or(ReplaceError::Unavailable)?;
    let replacement_path = staged_replacement(parent, bytes)?;
    if !path.exists() {
        if expected.is_some() {
            let _ = fs::remove_file(&replacement_path);
            return Err(ReplaceError::ExternalConflict);
        }
        let from = CString::new(replacement_path.as_os_str().as_bytes())
            .map_err(|_| ReplaceError::Unavailable)?;
        let to =
            CString::new(path.as_os_str().as_bytes()).map_err(|_| ReplaceError::Unavailable)?;
        // SAFETY: RENAME_EXCL atomically installs only while target remains absent.
        return if unsafe {
            renameatx_np(
                libc::AT_FDCWD,
                from.as_ptr(),
                libc::AT_FDCWD,
                to.as_ptr(),
                RENAME_EXCL,
            )
        } == 0
        {
            Ok(())
        } else {
            let _ = fs::remove_file(replacement_path);
            Err(ReplaceError::ExternalConflict)
        };
    }
    let from = CString::new(replacement_path.as_os_str().as_bytes())
        .map_err(|_| ReplaceError::Unavailable)?;
    let to = CString::new(path.as_os_str().as_bytes()).map_err(|_| ReplaceError::Unavailable)?;
    // SAFETY: both C strings are valid absolute paths; renameatx_np atomically swaps two entries.
    if unsafe {
        renameatx_np(
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            RENAME_SWAP,
        )
    } != 0
    {
        let _ = fs::remove_file(replacement_path);
        return Err(ReplaceError::Unavailable);
    }
    let displaced = fs::read(&replacement_path)
        .map_err(|_| ReplaceError::NeedsAttention(replacement_path.clone()))?;
    if expected != Some(digest(&displaced).as_str()) {
        // SAFETY: same validated paths; a second atomic swap restores the original target.
        if unsafe {
            renameatx_np(
                libc::AT_FDCWD,
                from.as_ptr(),
                libc::AT_FDCWD,
                to.as_ptr(),
                RENAME_SWAP,
            )
        } != 0
        {
            return Err(ReplaceError::NeedsAttention(replacement_path));
        }
        fs::remove_file(replacement_path).map_err(|_| ReplaceError::Unavailable)?;
        return Err(ReplaceError::ExternalConflict);
    }
    fs::remove_file(&replacement_path).map_err(|_| ReplaceError::NeedsAttention(replacement_path))
}

#[cfg(target_os = "macos")]
fn macos_delete(
    path: &Path,
    expected: &str,
    after_move: impl FnOnce(),
) -> Result<(), ReplaceError> {
    use std::os::unix::ffi::OsStrExt;
    const RENAME_EXCL: u32 = 0x0000_0004;
    unsafe extern "C" {
        fn renameatx_np(fromfd: i32, from: *const i8, tofd: i32, to: *const i8, flags: u32) -> i32;
    }
    let parent = path.parent().ok_or(ReplaceError::Unavailable)?;
    let displaced = vacant_unique_path(parent)?;
    let from = CString::new(path.as_os_str().as_bytes()).map_err(|_| ReplaceError::Unavailable)?;
    let to =
        CString::new(displaced.as_os_str().as_bytes()).map_err(|_| ReplaceError::Unavailable)?;
    // SAFETY: valid paths on one volume; RENAME_EXCL atomically moves without overwriting evidence.
    if unsafe {
        renameatx_np(
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            RENAME_EXCL,
        )
    } != 0
    {
        return Err(ReplaceError::ExternalConflict);
    }
    after_move();
    let matches = fs::read(&displaced)
        .map(|bytes| digest(&bytes) == expected)
        .map_err(|_| ReplaceError::NeedsAttention(displaced.clone()))?;
    if matches && !path.exists() {
        return fs::remove_file(&displaced).map_err(|_| ReplaceError::NeedsAttention(displaced));
    }
    // SAFETY: RENAME_EXCL restores only if no concurrent creator now occupies the target.
    if unsafe {
        renameatx_np(
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::AT_FDCWD,
            from.as_ptr(),
            RENAME_EXCL,
        )
    } != 0
    {
        return Err(ReplaceError::NeedsAttention(displaced));
    }
    Err(ReplaceError::ExternalConflict)
}

#[cfg(target_os = "windows")]
fn windows_replace(path: &Path, bytes: &[u8], expected: Option<&str>) -> Result<(), ReplaceError> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::Storage::FileSystem::{
        MOVEFILE_WRITE_THROUGH, MoveFileExW, REPLACEFILE_IGNORE_MERGE_ERRORS, ReplaceFileW,
    };
    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain(Some(0)).collect()
    }
    fn replace_file(
        target: &[u16],
        replacement: &[u16],
        backup: &[u16],
        flags: u32,
    ) -> Result<(), u32> {
        // SAFETY: all slices contain stable nul-terminated paths for the duration of the call.
        if unsafe {
            ReplaceFileW(
                target.as_ptr(),
                replacement.as_ptr(),
                backup.as_ptr(),
                flags,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        } != 0
        {
            Ok(())
        } else {
            // SAFETY: GetLastError is sampled immediately after the failed call on this thread.
            Err(unsafe { GetLastError() })
        }
    }
    let parent = path.parent().ok_or(ReplaceError::Unavailable)?;
    let replacement_path = staged_replacement(parent, bytes)?;
    let target_w = wide(path);
    let replacement_w = wide(&replacement_path);
    if !path.exists() {
        if expected.is_some() {
            let _ = fs::remove_file(&replacement_path);
            return Err(ReplaceError::ExternalConflict);
        }
        // SAFETY: valid nul-terminated paths; without REPLACE_EXISTING a concurrent creator wins.
        return if unsafe {
            MoveFileExW(
                replacement_w.as_ptr(),
                target_w.as_ptr(),
                MOVEFILE_WRITE_THROUGH,
            )
        } != 0
        {
            Ok(())
        } else {
            let _ = fs::remove_file(replacement_path);
            Err(ReplaceError::ExternalConflict)
        };
    }
    // Reserve with create-new semantics, then vacate the unique name required by ReplaceFileW.
    // If another process wins the tiny name-reuse race, ReplaceFileW fails without replacing the
    // target; it never overwrites an existing backup file.
    let backup_path = vacant_unique_path(parent)?;
    let backup_w = wide(&backup_path);
    // Preserve the replaced file's ACLs and metadata whenever Windows can merge them. Some
    // protected temporary roots deny WRITE_DAC even to their creating process; the documented
    // fallback keeps the atomic replacement contract but uses the replacement file's inherited
    // directory ACL instead.
    let first_attempt = replace_file(&target_w, &replacement_w, &backup_w, 0);
    let replacement_result = match first_attempt {
        Ok(()) => Ok(()),
        Err(_) if !backup_path.exists() && path.exists() && replacement_path.exists() => {
            replace_file(
                &target_w,
                &replacement_w,
                &backup_w,
                REPLACEFILE_IGNORE_MERGE_ERRORS,
            )
        }
        Err(error) => Err(error),
    };
    if let Err(error) = replacement_result {
        if backup_path.exists() {
            return Err(ReplaceError::NeedsAttention(backup_path));
        }
        let _ = fs::remove_file(replacement_path);
        return Err(ReplaceError::Windows(error));
    }
    let displaced =
        fs::read(&backup_path).map_err(|_| ReplaceError::NeedsAttention(backup_path.clone()))?;
    if expected != Some(digest(&displaced).as_str()) {
        let recovery_path = vacant_unique_path(parent)
            .map_err(|_| ReplaceError::NeedsAttention(backup_path.clone()))?;
        let recovery_w = wide(&recovery_path);
        // Restore first with metadata preservation, then use the documented ACL-merge fallback.
        let restore_result = match replace_file(&target_w, &backup_w, &recovery_w, 0) {
            Ok(()) => Ok(()),
            Err(_) if !recovery_path.exists() && path.exists() && backup_path.exists() => {
                replace_file(
                    &target_w,
                    &backup_w,
                    &recovery_w,
                    REPLACEFILE_IGNORE_MERGE_ERRORS,
                )
            }
            Err(error) => Err(error),
        };
        if restore_result.is_err() {
            return Err(ReplaceError::NeedsAttention(backup_path));
        }
        let _ = fs::remove_file(recovery_path);
        return Err(ReplaceError::ExternalConflict);
    }
    fs::remove_file(&backup_path).map_err(|_| ReplaceError::NeedsAttention(backup_path))
}

#[cfg(target_os = "windows")]
fn windows_delete(
    path: &Path,
    expected: &str,
    after_move: impl FnOnce(),
) -> Result<(), ReplaceError> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_WRITE_THROUGH, MoveFileExW};
    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain(Some(0)).collect()
    }
    let parent = path.parent().ok_or(ReplaceError::Unavailable)?;
    let displaced = vacant_unique_path(parent)?;
    let from = wide(path);
    let to = wide(&displaced);
    // SAFETY: valid nul-terminated same-volume paths; no replace flag preserves any destination.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_WRITE_THROUGH) } == 0 {
        return Err(ReplaceError::ExternalConflict);
    }
    after_move();
    let matches = fs::read(&displaced)
        .map(|bytes| digest(&bytes) == expected)
        .map_err(|_| ReplaceError::NeedsAttention(displaced.clone()))?;
    if matches && !path.exists() {
        return fs::remove_file(&displaced).map_err(|_| ReplaceError::NeedsAttention(displaced));
    }
    // SAFETY: moving back without REPLACE_EXISTING cannot overwrite a concurrent creator.
    if unsafe { MoveFileExW(to.as_ptr(), from.as_ptr(), MOVEFILE_WRITE_THROUGH) } == 0 {
        return Err(ReplaceError::NeedsAttention(displaced));
    }
    Err(ReplaceError::ExternalConflict)
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn delete_digest_mismatch_atomically_restores_original() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("config.toml");
        fs::write(&path, b"external").unwrap();

        assert!(matches!(
            macos_delete(&path, &digest(b"expected"), || {}),
            Err(ReplaceError::ExternalConflict)
        ));
        assert_eq!(fs::read(path).unwrap(), b"external");
    }

    #[test]
    fn delete_post_move_creator_is_not_overwritten_and_retains_evidence() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("config.toml");
        fs::write(&path, b"expected").unwrap();

        let error = macos_delete(&path, &digest(b"expected"), || {
            fs::write(&path, b"external").unwrap();
        })
        .unwrap_err();
        let ReplaceError::NeedsAttention(evidence) = error else {
            panic!("expected retained recovery evidence");
        };
        assert_eq!(fs::read(path).unwrap(), b"external");
        assert_eq!(fs::read(evidence).unwrap(), b"expected");
    }
}

#[cfg(all(test, target_os = "windows"))]
mod windows_tests {
    use super::*;

    #[test]
    fn file_identity_is_stable_and_distinguishes_directories() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();

        let first_identity = windows_file_identity(first.path()).unwrap();
        assert_eq!(first_identity, windows_file_identity(first.path()).unwrap());
        assert_ne!(
            first_identity,
            windows_file_identity(second.path()).unwrap()
        );
    }

    #[test]
    fn replace_existing_file_retains_atomic_compare_and_swap_contract() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("config.toml");
        fs::write(&path, b"before").unwrap();

        replace_if_unchanged(&path, b"after", Some(&digest(b"before"))).unwrap();

        assert_eq!(fs::read(path).unwrap(), b"after");
    }

    #[test]
    fn replace_existing_file_restores_displaced_content_on_digest_mismatch() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("config.toml");
        fs::write(&path, b"external").unwrap();

        assert!(matches!(
            replace_if_unchanged(&path, b"after", Some(&digest(b"expected"))),
            Err(ReplaceError::ExternalConflict)
        ));
        assert_eq!(fs::read(path).unwrap(), b"external");
    }
}
