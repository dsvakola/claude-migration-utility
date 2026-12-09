//! Detects the developer tools that should be reinstalled on the new PC.

use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use super::registry;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tool {
    pub id: &'static str,
    pub name: &'static str,
    pub version: Option<String>,
    pub path: Option<PathBuf>,
    pub found: bool,
}

struct Spec {
    id: &'static str,
    name: &'static str,
    /// Program names to look for, without extension.
    programs: &'static [&'static str],
    args: &'static [&'static str],
}

const SPECS: &[Spec] = &[
    Spec {
        id: "claude-code",
        name: "Claude Code (command line)",
        programs: &["claude"],
        args: &["--version"],
    },
    Spec {
        id: "node",
        name: "Node.js",
        programs: &["node"],
        args: &["--version"],
    },
    Spec {
        id: "pnpm",
        name: "pnpm",
        programs: &["pnpm"],
        args: &["--version"],
    },
    Spec {
        id: "rust",
        name: "Rust (rustup, cargo)",
        programs: &["cargo"],
        args: &["--version"],
    },
    Spec {
        id: "git",
        name: "Git",
        programs: &["git"],
        args: &["--version"],
    },
    Spec {
        id: "gh",
        name: "GitHub CLI",
        programs: &["gh"],
        args: &["--version"],
    },
    Spec {
        id: "vscode",
        name: "Visual Studio Code",
        programs: &["code"],
        args: &["--version"],
    },
    Spec {
        id: "python",
        name: "Python",
        programs: &["python", "py"],
        args: &["--version"],
    },
];

/// Extra folders searched besides PATH (tools installed for this user only).
fn extra_dirs(home: &Path, local: &Path) -> Vec<PathBuf> {
    vec![
        home.join(".local").join("bin"),
        home.join(".cargo").join("bin"),
        local.join("pnpm"),
        local.join("Programs").join("Microsoft VS Code").join("bin"),
        PathBuf::from(r"C:\Program Files\Git\cmd"),
        PathBuf::from(r"C:\Program Files\GitHub CLI"),
        PathBuf::from(r"C:\Program Files\nodejs"),
    ]
}

fn find_program(names: &[&str], dirs: &[PathBuf]) -> Option<PathBuf> {
    for name in names {
        for dir in dirs {
            // Store "app execution aliases" (e.g. python.exe) only open the Store.
            if dir
                .to_string_lossy()
                .to_ascii_lowercase()
                .contains("windowsapps")
            {
                continue;
            }
            for ext in ["exe", "cmd", "bat"] {
                let candidate = dir.join(format!("{name}.{ext}"));
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

/// Runs a program hidden, with a time limit, and returns its first output line.
fn first_line_of(program: &Path, args: &[&str]) -> Option<String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .ok()?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() < TIMEOUT => thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut text = String::new();
    if let Some(mut out) = child.stdout.take() {
        let _ = out.read_to_string(&mut text);
    }
    if text.trim().is_empty()
        && let Some(mut err) = child.stderr.take()
    {
        let _ = err.read_to_string(&mut text);
    }
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(str::to_string)
}

/// Picks the first version-looking word, e.g. "git version 2.56.1.windows.1" -> "2.56.1.windows.1".
pub fn version_from(line: &str) -> Option<String> {
    line.split_whitespace()
        .map(|w| {
            w.trim_start_matches(['v', 'V'])
                .trim_end_matches([',', ')'])
        })
        .find(|w| {
            let mut parts = w.split('.');
            parts
                .next()
                .is_some_and(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
                && parts
                    .next()
                    .is_some_and(|p| p.starts_with(|c: char| c.is_ascii_digit()))
        })
        .map(str::to_string)
}

fn webview2() -> Tool {
    const CLIENT: &str = r"Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
    let version = [
        (
            registry::HKEY_LOCAL_MACHINE,
            format!(r"SOFTWARE\WOW6432Node\{CLIENT}"),
        ),
        (registry::HKEY_LOCAL_MACHINE, format!(r"SOFTWARE\{CLIENT}")),
        (registry::HKEY_CURRENT_USER, format!(r"Software\{CLIENT}")),
    ]
    .into_iter()
    .find_map(|(root, key)| registry::read_string(root, &key, "pv"))
    .filter(|v| !v.is_empty() && v != "0.0.0.0");
    Tool {
        id: "webview2",
        name: "Microsoft Edge WebView2 Runtime",
        found: version.is_some(),
        version,
        path: None,
    }
}

fn build_tools() -> Tool {
    let vswhere =
        PathBuf::from(r"C:\Program Files (x86)\Microsoft Visual Studio\Installer\vswhere.exe");
    let line = vswhere.is_file().then(|| {
        first_line_of(
            &vswhere,
            &[
                "-products",
                "*",
                "-requires",
                "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
                "-property",
                "catalog_productDisplayVersion",
            ],
        )
    });
    let version = line.flatten();
    Tool {
        id: "msvc",
        name: "Microsoft C++ Build Tools",
        found: version.is_some(),
        version,
        path: None,
    }
}

fn claude_desktop(local: &Path) -> Tool {
    let store = std::fs::read_dir(local.join("Packages"))
        .ok()
        .and_then(|d| {
            d.flatten()
                .find(|e| e.file_name().to_string_lossy().starts_with("Claude_"))
        })
        .map(|e| e.path());
    let classic = local.join("AnthropicClaude");
    let path = store.or_else(|| classic.is_dir().then_some(classic));
    Tool {
        id: "claude-desktop",
        name: "Claude Desktop",
        found: path.is_some(),
        version: None,
        path,
    }
}

/// Replaces `%NAME%` with the value of that environment variable.
fn expand_vars(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) => {
                let name = &after[..end];
                match std::env::var(name) {
                    Ok(v) if !name.is_empty() => out.push_str(&v),
                    _ => {
                        out.push('%');
                        out.push_str(name);
                        out.push('%');
                    }
                }
                rest = &after[end + 1..];
            }
            None => {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// PATH as stored now (machine and user), so a tool installed after this
/// program started is still found.
fn registry_path_dirs() -> Vec<PathBuf> {
    [
        (
            registry::HKEY_LOCAL_MACHINE,
            r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
        ),
        (registry::HKEY_CURRENT_USER, "Environment"),
    ]
    .into_iter()
    .filter_map(|(root, key)| registry::read_string(root, key, "Path"))
    .flat_map(|p| {
        p.split(';')
            .map(str::trim)
            .filter(|d| !d.is_empty())
            .map(|d| PathBuf::from(expand_vars(d)))
            .collect::<Vec<_>>()
    })
    .collect()
}

/// Detects all tools, running the version checks in parallel.
pub fn detect(home: &Path, local: &Path) -> Vec<Tool> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    for d in registry_path_dirs() {
        if !dirs.contains(&d) {
            dirs.push(d);
        }
    }
    dirs.extend(extra_dirs(home, local));

    let mut tools = vec![claude_desktop(local)];
    let handles: Vec<_> = SPECS
        .iter()
        .map(|spec| {
            let dirs = dirs.clone();
            thread::spawn(move || {
                let path = find_program(spec.programs, &dirs);
                let version = path
                    .as_deref()
                    .and_then(|p| first_line_of(p, spec.args))
                    .and_then(|l| version_from(&l));
                Tool {
                    id: spec.id,
                    name: spec.name,
                    found: path.is_some(),
                    version,
                    path,
                }
            })
        })
        .collect();
    let extra = thread::spawn(|| (build_tools(), webview2()));
    for (spec, h) in SPECS.iter().zip(handles) {
        tools.push(h.join().unwrap_or(Tool {
            id: spec.id,
            name: spec.name,
            version: None,
            path: None,
            found: false,
        }));
    }
    if let Ok((msvc, wv)) = extra.join() {
        tools.push(msvc);
        tools.push(wv);
    }
    tools
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_extracted() {
        assert_eq!(
            version_from("git version 2.56.1.windows.1").as_deref(),
            Some("2.56.1.windows.1")
        );
        assert_eq!(version_from("v24.21.0").as_deref(), Some("24.21.0"));
        assert_eq!(
            version_from("cargo 1.99.1 (5f94df478 2026-08-27)").as_deref(),
            Some("1.99.1")
        );
        assert_eq!(
            version_from("2.1.40 (Claude Code)").as_deref(),
            Some("2.1.40")
        );
        assert_eq!(version_from("Python 3.14.0").as_deref(), Some("3.14.0"));
        assert_eq!(version_from("no version here"), None);
    }

    #[test]
    fn variables_in_paths_are_expanded() {
        let windir = std::env::var("SystemRoot").unwrap_or_default();
        assert_eq!(
            expand_vars(r"%SystemRoot%\System32"),
            format!(r"{windir}\System32")
        );
        assert_eq!(expand_vars(r"%NO_SUCH_VAR_X%"), r"%NO_SUCH_VAR_X%");
        assert_eq!(expand_vars("50%"), "50%");
        assert!(!registry_path_dirs().is_empty());
    }

    #[test]
    fn program_lookup_uses_given_folders() {
        let t = crate::testutil::TempDir::new("tools-find");
        let bin = t.dir("bin");
        t.file("bin/mytool.cmd", 1);
        assert_eq!(
            find_program(&["mytool"], std::slice::from_ref(&bin)),
            Some(bin.join("mytool.cmd"))
        );
        assert_eq!(find_program(&["other"], &[bin]), None);
    }
}
