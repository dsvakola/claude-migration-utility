//! Searches every local drive for folders that Claude has been used in,
//! recognised by a `CLAUDE.md` file, a `.claude` folder or a `.mcp.json` file.

use std::fs;
use std::path::{Path, PathBuf};

use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
use windows::core::PCWSTR;

use super::projects::{is_inside, key};
use super::rules;
use super::walk::{Cancelled, Progress};

/// How deep below a drive root the search goes (e.g. `H:\Claude\Project\src` is 3).
const MAX_DEPTH: usize = 7;

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;

/// Local hard disks and USB drives (network drives and CD/DVD are skipped).
pub fn local_drives() -> Vec<PathBuf> {
    // SAFETY: GetLogicalDrives takes no arguments and only returns a bit mask.
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for i in 0..26u8 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let root = format!("{}:\\", char::from(b'A' + i));
        let wide: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: `wide` is a valid null-terminated UTF-16 string for the call.
        let kind = unsafe { GetDriveTypeW(PCWSTR(wide.as_ptr())) };
        if kind == DRIVE_FIXED || kind == DRIVE_REMOVABLE {
            out.push(PathBuf::from(root));
        }
    }
    out
}

/// Folders never searched: system, program and cache folders.
fn skip_dir(parent: &Path, name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.starts_with('$')
        || matches!(
            n.as_str(),
            "windows"
                | "program files"
                | "program files (x86)"
                | "programdata"
                | "system volume information"
                | "recovery"
                | "perflogs"
                | "appdata"
                | "msocache"
                | "config.msi"
                | ".git"
                | ".cache"
                | ".cargo"
                | ".rustup"
                | ".npm"
                | ".vscode"
                | "windowsapps"
        )
        || rules::project_excluded_dir(parent, name)
}

/// True when the folder holds a Claude marker.
fn is_claude_folder(dir: &Path, home_claude: &Path) -> bool {
    dir.join("CLAUDE.md").is_file() || dir.join(".mcp.json").is_file() || {
        let c = dir.join(".claude");
        c.is_dir() && c != home_claude
    }
}

/// Searches the given roots (normally every local drive) and returns the
/// Claude project folders found, skipping anything under `skip_under`.
pub fn search(
    roots: &[PathBuf],
    home: &Path,
    skip_under: &[PathBuf],
    p: &mut Progress<'_>,
) -> Result<Vec<PathBuf>, Cancelled> {
    let home_claude = home.join(".claude");
    let skip_keys: Vec<String> = skip_under
        .iter()
        .chain(std::iter::once(&home_claude))
        .map(|s| key(&s.to_string_lossy()))
        .collect();
    let home_key = key(&home.to_string_lossy());
    let mut found = Vec::new();

    for root in roots {
        let mut stack: Vec<(PathBuf, usize)> = vec![(root.clone(), 0)];
        while let Some((dir, depth)) = stack.pop() {
            p.visit(&dir)?;
            let dk = key(&dir.to_string_lossy());
            if skip_keys.iter().any(|s| dk == *s || is_inside(&dk, s)) {
                continue;
            }
            // The user profile itself is not a project, but folders inside it can be.
            if depth > 0 && dk != home_key && is_claude_folder(&dir, &home_claude) {
                found.push(dir.clone());
            }
            if depth >= MAX_DEPTH {
                continue;
            }
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for e in entries.flatten() {
                let Ok(ft) = e.file_type() else { continue };
                if !ft.is_dir() || ft.is_symlink() {
                    continue;
                }
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') && name != ".claude" || skip_dir(&dir, &name) {
                    continue;
                }
                if name == ".claude" {
                    continue; // the marker itself, not a project
                }
                stack.push((e.path(), depth + 1));
            }
        }
    }
    found.sort_by_key(|f| key(&f.to_string_lossy()));
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;
    use std::sync::atomic::AtomicBool;

    fn run(roots: &[PathBuf], home: &Path, skip: &[PathBuf]) -> Vec<PathBuf> {
        let cancel = AtomicBool::new(false);
        let mut emit = |_: &super::super::walk::Snapshot<'_>| {};
        let mut p = Progress::new(&cancel, &mut emit);
        search(roots, home, skip, &mut p).expect("search")
    }

    #[test]
    fn finds_projects_by_their_markers() {
        let t = TempDir::new("drives-find");
        let home = t.dir("Users/me");
        t.file("Users/me/.claude/settings.json", 1); // the user's own .claude: not a project
        t.file("Work/A/CLAUDE.md", 1);
        t.file("Work/B/.claude/settings.local.json", 1);
        t.file("Work/Deep/x/y/C/.mcp.json", 1);
        t.file("Work/Plain/readme.txt", 1);
        t.file("Work/A/node_modules/pkg/CLAUDE.md", 1); // skipped folder
        t.file("Windows/Tool/CLAUDE.md", 1); // system folder
        t.file("Users/me/Docs/D/CLAUDE.md", 1); // inside the profile is fine
        t.file("Users/me/AppData/Local/Claude-Data/x/CLAUDE.md", 1);

        let found = run(&[t.path().to_path_buf()], &home, &[]);
        let names: Vec<String> = found
            .iter()
            .map(|f| {
                f.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
            })
            .collect();
        assert_eq!(names, vec!["D", "A", "B", "C"]);
    }

    #[test]
    fn skip_list_and_depth_are_respected() {
        let t = TempDir::new("drives-skip");
        let home = t.dir("home");
        let skipped = t.dir("data");
        t.file("data/inner/CLAUDE.md", 1);
        t.file("1/2/3/4/5/6/7/8/CLAUDE.md", 1); // deeper than MAX_DEPTH
        let found = run(&[t.path().to_path_buf()], &home, &[skipped]);
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn this_pc_has_at_least_one_drive() {
        assert!(
            local_drives()
                .iter()
                .any(|d| d.to_string_lossy().len() == 3)
        );
    }
}
