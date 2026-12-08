//! Small Windows helpers: local time, free disk space.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::core::PCWSTR;

/// Local date and time as (`2026-12-08 15:40`, `2026-12-08_1540`).
pub fn local_time() -> (String, String) {
    // SAFETY: GetLocalTime has no inputs and returns a plain struct.
    let t = unsafe { GetLocalTime() };
    (
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute
        ),
        format!(
            "{:04}-{:02}-{:02}_{:02}{:02}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute
        ),
    )
}

/// Bytes free for the current user on the drive holding `dir`.
pub fn free_space(dir: &Path) -> Option<u64> {
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut free = 0u64;
    // SAFETY: `wide` is null-terminated and `free` outlives the call.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(wide.as_ptr()), Some(&mut free), None, None) }.ok()?;
    Some(free)
}
