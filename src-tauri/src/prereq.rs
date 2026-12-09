//! Programs the backed-up PC had: which are missing here, and installing
//! them with winget (Windows Package Manager). winget runs hidden; its
//! output is passed on line by line.

use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use serde::Serialize;

use crate::backup::control::Control;
use crate::backup::format::ToolInfo;
use crate::error::AppError;
use crate::scanner::tools;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// winget: no newer version / already installed.
const ALREADY: [i32; 2] = [0x8A15_002B_u32 as i32, 0x8A15_0061_u32 as i32];
/// Installed, a restart is needed.
const REBOOT: [i32; 2] = [3010, 0x8A15_0109_u32 as i32];
const KEEP_LINES: usize = 30;

/// Claude itself is always offered, even if the backup did not list it.
const ALWAYS: [&str; 2] = ["claude-desktop", "claude-code"];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Prerequisite {
    pub id: String,
    pub name: String,
    /// Version on the backed-up PC, when known.
    pub old_version: Option<String>,
    pub installed: bool,
    pub version: Option<String>,
    /// winget package that installs it (empty: cannot be installed here).
    pub package: String,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallReport {
    pub ok: bool,
    pub already: bool,
    pub restart_needed: bool,
    pub code: i32,
    pub message: String,
    pub output: Vec<String>,
}

/// The winget package for a tool, and extra arguments.
fn package_for(id: &str, old_version: Option<&str>) -> Option<(String, Vec<&'static str>)> {
    let p = match id {
        "claude-desktop" => "Anthropic.Claude",
        "claude-code" => "Anthropic.ClaudeCode",
        "node" => "OpenJS.NodeJS.LTS",
        "pnpm" => "pnpm.pnpm",
        "rust" => "Rustlang.Rustup",
        "git" => "Git.Git",
        "gh" => "GitHub.cli",
        "vscode" => "Microsoft.VisualStudioCode",
        "webview2" => "Microsoft.EdgeWebView2Runtime",
        "python" => {
            let minor = old_version
                .and_then(|v| v.split('.').nth(1))
                .and_then(|m| m.parse::<u32>().ok())
                .filter(|m| (10..=20).contains(m))
                .unwrap_or(14);
            return Some((format!("Python.Python.3.{minor}"), vec!["--silent"]));
        }
        "msvc" => {
            return Some((
                "Microsoft.VisualStudio.BuildTools".into(),
                vec![
                    "--override",
                    "--passive --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended",
                ],
            ));
        }
        _ => return None,
    };
    Some((p.to_string(), vec!["--silent"]))
}

fn old_version(t: &ToolInfo) -> Option<String> {
    t.note
        .strip_prefix("Version ")
        .and_then(|rest| rest.split(';').next())
        .and_then(tools::version_from)
}

/// Compares the backup's tool list with this PC.
pub fn check(backed_up: &[ToolInfo], home: &Path, local: &Path) -> Vec<Prerequisite> {
    let here = tools::detect(home, local);
    let mut wanted: Vec<(String, String, Option<String>)> = ALWAYS
        .iter()
        .filter(|id| !backed_up.iter().any(|t| t.id == **id))
        .filter_map(|id| {
            here.iter()
                .find(|t| t.id == *id)
                .map(|t| (id.to_string(), t.name.to_string(), None))
        })
        .collect();
    wanted.extend(
        backed_up
            .iter()
            .map(|t| (t.id.clone(), t.name.clone(), old_version(t))),
    );
    wanted
        .into_iter()
        .map(|(id, name, old)| {
            let found = here.iter().find(|t| t.id == id);
            Prerequisite {
                package: package_for(&id, old.as_deref())
                    .map(|(p, _)| p)
                    .unwrap_or_default(),
                installed: found.is_some_and(|t| t.found),
                version: found.and_then(|t| t.version.clone()),
                old_version: old,
                name,
                id,
            }
        })
        .collect()
}

fn winget() -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from)?;
    let alias = local.join(r"Microsoft\WindowsApps\winget.exe");
    if alias.exists() {
        return Some(alias);
    }
    std::env::var_os("PATH").and_then(|p| {
        std::env::split_paths(&p)
            .map(|d| d.join("winget.exe"))
            .find(|f| f.exists())
    })
}

/// True for winget's spinner and progress-bar lines.
fn is_noise(line: &str) -> bool {
    let t = line.trim();
    t.is_empty()
        || t.chars().all(|c| matches!(c, '-' | '\\' | '|' | '/' | ' '))
        || t.contains('█')
        || t.contains('▒')
}

/// Installs one tool with winget. `on_line` receives each output line.
/// Cancelling stops winget (an installer it already started may finish).
pub fn install(
    id: &str,
    old_version: Option<&str>,
    ctl: &Control<'_>,
    on_line: &mut dyn FnMut(&str),
) -> Result<InstallReport, AppError> {
    let (package, extra) = package_for(id, old_version).ok_or_else(|| {
        AppError::Message("This program cannot be installed automatically.".into())
    })?;
    let exe = winget().ok_or_else(|| {
        AppError::Message(
            "winget is not on this PC. Install \"App Installer\" from the Microsoft Store, then try again."
                .into(),
        )
    })?;
    let mut cmd = Command::new(&exe);
    cmd.args([
        "install",
        "--id",
        &package,
        "--exact",
        "--source",
        "winget",
        "--accept-package-agreements",
        "--accept-source-agreements",
        "--disable-interactivity",
    ])
    .args(&extra)
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null())
    .creation_flags(CREATE_NO_WINDOW);
    let mut child = cmd
        .spawn()
        .map_err(|e| AppError::Message(format!("winget could not be started: {e}")))?;

    let (tx, rx) = mpsc::channel::<String>();
    let mut stdout = child.stdout.take();
    let reader = std::thread::spawn(move || {
        let Some(out) = stdout.as_mut() else { return };
        let mut buf = [0u8; 4096];
        let mut line = Vec::new();
        while let Ok(n) = out.read(&mut buf) {
            if n == 0 {
                break;
            }
            for &b in &buf[..n] {
                if b == b'\n' || b == b'\r' {
                    if !line.is_empty() {
                        let _ = tx.send(String::from_utf8_lossy(&line).into_owned());
                        line.clear();
                    }
                } else {
                    line.push(b);
                }
            }
        }
        if !line.is_empty() {
            let _ = tx.send(String::from_utf8_lossy(&line).into_owned());
        }
    });

    let mut output: Vec<String> = Vec::new();
    let status = loop {
        while let Ok(l) = rx.try_recv() {
            if !is_noise(&l) {
                let l = l.trim().to_string();
                on_line(&l);
                output.push(l);
                if output.len() > KEEP_LINES {
                    output.remove(0);
                }
            }
        }
        if ctl.cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            let _ = reader.join();
            return Err(AppError::Message(
                "The installation was stopped. If its installer had already started, it may still finish."
                    .into(),
            ));
        }
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => {
                return Err(AppError::Message(format!(
                    "winget stopped unexpectedly: {e}"
                )));
            }
        }
    };
    let _ = reader.join();
    for l in rx.try_iter() {
        if !is_noise(&l) {
            on_line(l.trim());
            output.push(l.trim().to_string());
        }
    }
    let code = status.code().unwrap_or(-1);
    let already = ALREADY.contains(&code);
    let restart_needed = REBOOT.contains(&code);
    let ok = code == 0 || already || restart_needed;
    let message = if already {
        "Already installed.".to_string()
    } else if restart_needed {
        "Installed. Restart Windows to finish.".to_string()
    } else if ok {
        "Installed.".to_string()
    } else {
        let last = output.last().cloned().unwrap_or_default();
        format!("winget reported error 0x{:08X}. {last}", code as u32)
    };
    if output.len() > KEEP_LINES {
        output.drain(..output.len() - KEEP_LINES);
    }
    Ok(InstallReport {
        ok,
        already,
        restart_needed,
        code,
        message,
        output,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(id: &str, note: &str) -> ToolInfo {
        ToolInfo {
            id: id.into(),
            name: id.into(),
            note: note.into(),
            path: String::new(),
        }
    }

    #[test]
    fn every_scanned_tool_has_a_package() {
        for id in [
            "claude-desktop",
            "claude-code",
            "node",
            "pnpm",
            "rust",
            "git",
            "gh",
            "vscode",
            "python",
            "msvc",
            "webview2",
        ] {
            assert!(package_for(id, None).is_some(), "{id}");
        }
        assert!(package_for("unknown", None).is_none());
    }

    #[test]
    fn python_follows_the_old_version() {
        assert_eq!(
            package_for("python", Some("3.12.4"))
                .map(|p| p.0)
                .as_deref(),
            Some("Python.Python.3.12")
        );
        assert_eq!(
            package_for("python", None).map(|p| p.0).as_deref(),
            Some("Python.Python.3.14")
        );
        assert_eq!(
            old_version(&tool(
                "python",
                "Version 3.13.1; will be installed on the new PC"
            ))
            .as_deref(),
            Some("3.13.1")
        );
        assert_eq!(
            old_version(&tool("python", "Installed; will be installed")),
            None
        );
    }

    #[test]
    fn spinner_lines_are_dropped() {
        assert!(is_noise("   - "));
        assert!(is_noise("\\"));
        assert!(is_noise("  ██████████▒▒▒▒  45%"));
        assert!(!is_noise("Successfully installed"));
    }

    #[test]
    fn check_lists_claude_first_and_marks_what_is_here() {
        let home = PathBuf::from(std::env::var("USERPROFILE").unwrap_or_default());
        let local = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_default());
        let list = check(&[tool("git", "Version 2.50.0; x")], &home, &local);
        let ids: Vec<&str> = list.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, vec!["claude-desktop", "claude-code", "git"]);
        let git = &list[2];
        assert_eq!(git.package, "Git.Git");
        assert_eq!(git.old_version.as_deref(), Some("2.50.0"));
        // This development PC has Git.
        assert!(git.installed);
    }
}
