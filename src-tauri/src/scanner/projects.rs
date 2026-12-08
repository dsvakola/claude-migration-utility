//! Finds the project folders Claude Code has worked in, from `.claude.json`
//! and from the session files under `.claude\projects`.

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

/// Why a detected project is not backed up by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Issue {
    Missing,
    TooBroad,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detected {
    pub path: PathBuf,
    pub sessions: u32,
    /// Sub-folders that were also used as projects; they are inside this one.
    pub nested: Vec<String>,
    pub issue: Option<Issue>,
}

/// Normalises a path to Windows form: back-slashes, upper-case drive letter,
/// no trailing separator (except for a drive root).
pub fn normalize(raw: &str) -> String {
    let mut s = raw.trim().replace('/', "\\");
    while s.len() > 3 && s.ends_with('\\') {
        s.pop();
    }
    let mut chars: Vec<char> = s.chars().collect();
    if chars.len() >= 2 && chars[1] == ':' {
        chars[0] = chars[0].to_ascii_uppercase();
    }
    chars.into_iter().collect()
}

pub fn key(path: &str) -> String {
    normalize(path).to_lowercase()
}

/// True when `child` is inside `parent` (both already keyed).
pub fn is_inside(child: &str, parent: &str) -> bool {
    child.len() > parent.len()
        && child.starts_with(parent)
        && (parent.ends_with('\\') || child.as_bytes()[parent.len()] == b'\\')
}

/// Reads the working folder recorded in a session file (`"cwd"` field).
fn session_cwd(file: &Path) -> Option<String> {
    let f = fs::File::open(file).ok()?;
    let reader = BufReader::new(f.take(512 * 1024));
    for line in reader.lines().map_while(Result::ok) {
        if !line.contains("\"cwd\"") {
            continue;
        }
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&line)
            && let Some(cwd) = v.get("cwd").and_then(|c| c.as_str())
        {
            return Some(cwd.to_string());
        }
    }
    None
}

/// Session folders under `.claude\projects`: working folder -> number of sessions.
fn sessions_by_folder(claude_dir: &Path) -> HashMap<String, (String, u32)> {
    let mut out: HashMap<String, (String, u32)> = HashMap::new();
    let Ok(dirs) = fs::read_dir(claude_dir.join("projects")) else {
        return out;
    };
    for dir in dirs.flatten() {
        if !dir.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            continue;
        }
        let Ok(files) = fs::read_dir(dir.path()) else {
            continue;
        };
        let mut jsonl: Vec<PathBuf> = files
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("jsonl"))
            })
            .collect();
        jsonl.sort();
        let count = u32::try_from(jsonl.len()).unwrap_or(u32::MAX);
        if let Some(cwd) = jsonl.iter().take(5).find_map(|f| session_cwd(f)) {
            let norm = normalize(&cwd);
            let entry = out.entry(key(&norm)).or_insert((norm, 0));
            entry.1 = entry.1.saturating_add(count);
        }
    }
    out
}

/// A folder too broad to copy as one project: a drive root, the user
/// profile (or one of its parents) or the Windows folder.
fn too_broad(k: &str, home_key: &str) -> bool {
    k.len() <= 3
        || k == home_key
        || is_inside(home_key, k)
        || k.starts_with("c:\\windows")
        || k == "c:\\program files"
        || k == "c:\\program files (x86)"
}

/// Detects project folders. Folders inside `skip_under` (for example the
/// Claude Desktop data folder) are ignored because they are backed up there.
pub fn detect(
    home: &Path,
    claude_json: Option<&serde_json::Value>,
    skip_under: &[PathBuf],
) -> Vec<Detected> {
    let claude_dir = home.join(".claude");
    let home_key = key(&home.to_string_lossy());
    let skip_keys: Vec<String> = skip_under
        .iter()
        .map(|p| key(&p.to_string_lossy()))
        .chain(std::iter::once(key(&claude_dir.to_string_lossy())))
        .collect();

    // key -> (display path, sessions)
    let mut found: HashMap<String, (String, u32)> = HashMap::new();
    if let Some(projects) = claude_json
        .and_then(|v| v.get("projects"))
        .and_then(|p| p.as_object())
    {
        for raw in projects.keys() {
            let norm = normalize(raw);
            found.entry(key(&norm)).or_insert((norm, 0));
        }
    }
    for (k, (norm, count)) in sessions_by_folder(&claude_dir) {
        let entry = found.entry(k).or_insert((norm, 0));
        entry.1 = entry.1.saturating_add(count);
    }

    let mut list: Vec<(String, String, u32)> = found
        .into_iter()
        .filter(|(k, _)| !skip_keys.iter().any(|s| k == s || is_inside(k, s)))
        .map(|(k, (d, c))| (k, d, c))
        .collect();
    // Parents first, so nested folders can be merged into them.
    list.sort_by(|a, b| a.0.len().cmp(&b.0.len()).then(a.0.cmp(&b.0)));

    let mut out: Vec<(String, Detected)> = Vec::new();
    for (k, display, sessions) in list {
        let path = PathBuf::from(&display);
        let issue = if too_broad(&k, &home_key) {
            Some(Issue::TooBroad)
        } else if !path.is_dir() {
            Some(Issue::Missing)
        } else {
            None
        };
        if issue.is_none()
            && let Some((_, parent)) = out
                .iter_mut()
                .find(|(pk, p)| p.issue.is_none() && is_inside(&k, pk))
        {
            parent.nested.push(display);
            parent.sessions = parent.sessions.saturating_add(sessions);
            continue;
        }
        out.push((
            k,
            Detected {
                path,
                sessions,
                nested: Vec::new(),
                issue,
            },
        ));
    }
    let mut result: Vec<Detected> = out.into_iter().map(|(_, d)| d).collect();
    result.sort_by(|a, b| {
        (a.issue.is_some(), a.path.to_string_lossy().to_lowercase())
            .cmp(&(b.issue.is_some(), b.path.to_string_lossy().to_lowercase()))
    });
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    #[test]
    fn normalize_paths() {
        assert_eq!(normalize("e:/Software/Claude/"), r"E:\Software\Claude");
        assert_eq!(normalize("C:/"), r"C:\");
        assert!(is_inside(r"h:\claude\rdm\design", r"h:\claude\rdm"));
        assert!(!is_inside(r"h:\claude\rdm2", r"h:\claude\rdm"));
        assert!(is_inside(r"c:\users\a", r"c:\"));
    }

    fn session(t: &TempDir, encoded: &str, file: &str, cwd: &str) {
        let line = serde_json::json!({ "type": "user", "cwd": cwd }).to_string();
        t.text(
            &format!("home/.claude/projects/{encoded}/{file}.jsonl"),
            &format!("{{\"type\":\"summary\"}}\n{line}\n"),
        );
    }

    #[test]
    fn detects_merges_and_flags_projects() {
        let t = TempDir::new("projects");
        let home = t.dir("home");
        let alpha = t.dir("work/Alpha");
        let alpha_design = t.dir("work/Alpha/design");
        let beta = t.dir("work/Beta");
        let desktop = t.dir("home/AppData/Local/Claude-Data/claude_x");
        let scratch = t.dir("home/AppData/Local/Claude-Data/claude_x/scratch-workspaces/s1");
        let gone = t.path().join("work/Gone");

        let s = |p: &Path| p.to_string_lossy().replace('\\', "/");
        let claude_json = serde_json::json!({ "projects": {
            s(&alpha): {}, s(&alpha_design): {}, s(&gone): {}, s(&scratch): {}, s(&home): {}
        }});
        session(&t, "alpha", "one", &alpha.to_string_lossy());
        session(&t, "alpha", "two", &alpha.to_string_lossy());
        session(&t, "beta", "one", &beta.to_string_lossy());

        let found = detect(&home, Some(&claude_json), &[desktop]);
        let names: Vec<String> = found
            .iter()
            .map(|d| {
                d.path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
            })
            .collect();
        // Usable first (alphabetical), then flagged ones.
        assert_eq!(names, vec!["Alpha", "Beta", "home", "Gone"]);
        assert_eq!(found[0].sessions, 2);
        assert_eq!(found[0].nested.len(), 1, "design merged into Alpha");
        assert_eq!(found[1].sessions, 1);
        assert_eq!(found[3].issue, Some(Issue::Missing));
        assert_eq!(found[2].issue, Some(Issue::TooBroad));
    }

    #[test]
    fn no_claude_folder_means_no_projects() {
        let t = TempDir::new("projects-empty");
        assert!(detect(t.path(), None, &[]).is_empty());
    }
}
