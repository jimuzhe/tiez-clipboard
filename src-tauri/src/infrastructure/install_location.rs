//! Is TieZ running from where it was installed, or from a temporary place?
//!
//! Opened straight from the DMG, or from a download macOS has not let out of
//! quarantine yet (App Translocation), TieZ runs from a read-only path that
//! goes away later: launch at login and updates cannot work from there.

#[cfg(any(target_os = "macos", test))]
use std::path::Path;

/// `read_only` tells whether the volume holding `exe` is mounted read-only.
/// A writable external drive under /Volumes is a real install location.
#[cfg(any(target_os = "macos", test))]
pub fn is_temporary_location(exe: &Path, read_only: impl FnOnce(&Path) -> bool) -> bool {
    let path = exe.to_string_lossy();
    if path.contains("/AppTranslocation/") {
        return true;
    }
    path.starts_with("/Volumes/") && read_only(exe)
}

#[cfg(target_os = "macos")]
fn is_read_only_volume(path: &Path) -> bool {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let Ok(c_path) = CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    let mut stat: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: c_path is a valid NUL-terminated string and stat a writable statfs.
    if unsafe { libc::statfs(c_path.as_ptr(), &mut stat) } != 0 {
        return false;
    }
    stat.f_flags & (libc::MNT_RDONLY as u32) != 0
}

/// Release builds on macOS only: dev builds run from the build folder.
pub fn running_from_temporary_location() -> bool {
    #[cfg(target_os = "macos")]
    {
        if cfg!(debug_assertions) {
            return false;
        }
        std::env::current_exe()
            .map(|exe| is_temporary_location(&exe, is_read_only_volume))
            .unwrap_or(false)
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::is_temporary_location;
    use std::path::Path;

    const EXE: &str = "TieZ.app/Contents/MacOS/tiez-app";

    #[test]
    fn translocated_copy_is_temporary() {
        let exe = format!("/private/var/folders/x/T/AppTranslocation/ABC-123/d/{EXE}");
        assert!(is_temporary_location(Path::new(&exe), |_| false));
    }

    #[test]
    fn mounted_dmg_is_temporary() {
        let exe = format!("/Volumes/TieZ/{EXE}");
        assert!(is_temporary_location(Path::new(&exe), |_| true));
    }

    #[test]
    fn writable_external_drive_is_an_install_location() {
        let exe = format!("/Volumes/External/Apps/{EXE}");
        assert!(!is_temporary_location(Path::new(&exe), |_| false));
    }

    #[test]
    fn applications_folder_is_an_install_location() {
        let exe = format!("/Applications/{EXE}");
        assert!(!is_temporary_location(Path::new(&exe), |_| true));
    }
}
