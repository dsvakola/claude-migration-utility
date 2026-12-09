//! Finds running Claude programs, which keep their settings files open
//! and may write over restored files.

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};

/// Program names (lower case) that belong to Claude Desktop or Claude Code.
const NAMES: [&str; 2] = ["claude.exe", "claude-code.exe"];

/// Names of the running Claude programs, each listed once.
pub fn running_claude() -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    // SAFETY: plain Win32 calls on a snapshot handle that is closed below;
    // the entry struct has its size field set as the API requires.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return found;
        };
        let mut e = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snap, &mut e).is_ok();
        while ok {
            let len = e
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(e.szExeFile.len());
            let name = String::from_utf16_lossy(&e.szExeFile[..len]);
            if NAMES.contains(&name.to_ascii_lowercase().as_str()) && !found.contains(&name) {
                found.push(name);
            }
            ok = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    found
}
