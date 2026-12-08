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
    /// Earlier locations of this folder that no longer exist (it was moved).
    pub moved_from: Vec<String>,
    /// Other folders with the same name that may be copies of this one.
    pub other_copies: Vec<String>,
    /// Found by searching the drives (not only from history).
    pub on_disk: bool,
    /// Set when this folder is an extra copy of another project (listed so
    /// the user can choose, but not selected by default).
    pub copy_of: Option<String>,
    /// The copy's newest file has the same date as the main folder's, so
    /// neither can be called older.
    pub same_date: bool,
    /// The folder looks like an old backup rather than a working project.
    pub backup: bool,
}

/// True for folders that look like a backup rather than a working project:
/// a copied user profile (it holds a `.claude.json` file or a
/// `.claude\projects` folder), or, for folders never used in a session, a
/// path part containing "backup".
pub fn looks_like_backup(path: &Path, sessions: u32) -> bool {
    sessions == 0
        && path.components().any(|c| {
            c.as_os_str()
                .to_string_lossy()
                .to_ascii_lowercase()
                .contains("backup")
        })
        || path.join(".claude.json").is_file()
        || path.join(".claude").join("projects").is_dir()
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
    on_disk: &[PathBuf],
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

    let disk_keys: Vec<String> = on_disk.iter().map(|p| key(&p.to_string_lossy())).collect();
    for p in on_disk {
        let norm = normalize(&p.to_string_lossy());
        found.entry(key(&norm)).or_insert((norm, 0));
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
        let on_disk = disk_keys.contains(&k);
        out.push((
            k,
            Detected {
                path,
                sessions,
                nested: Vec::new(),
                issue,
                moved_from: Vec::new(),
                other_copies: Vec::new(),
                on_disk,
                copy_of: None,
                same_date: false,
                backup: false,
            },
        ));
    }
    resolve_moved(&mut out);
    list_copies(&mut out);
    for (_, d) in out.iter_mut() {
        d.backup = d.issue.is_none() && looks_like_backup(&d.path, d.sessions);
    }
    let mut result: Vec<Detected> = out.into_iter().map(|(_, d)| d).collect();
    result.sort_by(|a, b| {
        (a.issue.is_some(), a.path.to_string_lossy().to_lowercase())
            .cmp(&(b.issue.is_some(), b.path.to_string_lossy().to_lowercase()))
    });
    result
}

/// Most recent modification time among a folder's entries (two levels deep,
/// rebuildable folders skipped).
fn newest_change(dir: &Path) -> std::time::SystemTime {
    let mut newest = std::time::SystemTime::UNIX_EPOCH;
    let mut stack = vec![(dir.to_path_buf(), 0u8)];
    while let Some((d, depth)) = stack.pop() {
        let Ok(entries) = fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            // Files only: copying a folder gives its sub-folders new dates.
            if let Ok(m) = e.metadata()
                && m.is_file()
                && let Ok(t) = m.modified()
            {
                newest = newest.max(t);
            }
            let name = e.file_name().to_string_lossy().into_owned();
            if depth < 1
                && e.file_type().is_ok_and(|t| t.is_dir())
                && !super::rules::project_excluded_dir(&d, &name)
                && name != ".git"
            {
                stack.push((e.path(), depth + 1));
            }
        }
    }
    newest
}

/// Lists every other copy of a project as an item of its own, so the user
/// sees all of them and can choose which to back up.
fn list_copies(out: &mut Vec<(String, Detected)>) {
    let mut added: Vec<(String, Detected)> = Vec::new();
    for (_, d) in out.iter() {
        let main = normalize(&d.path.to_string_lossy());
        for copy in &d.other_copies {
            let ck = key(copy);
            // Already listed (found on disk): marked below.
            if out.iter().chain(added.iter()).any(|(k, _)| *k == ck) {
                continue;
            }
            added.push((
                ck,
                Detected {
                    path: PathBuf::from(copy),
                    sessions: 0,
                    nested: Vec::new(),
                    issue: None,
                    moved_from: Vec::new(),
                    other_copies: Vec::new(),
                    on_disk: false,
                    copy_of: Some(main.clone()),
                    same_date: false,
                    backup: false,
                },
            ));
        }
    }
    // Copies that were already listed are marked as copies too.
    let marks: Vec<(String, String)> = out
        .iter()
        .flat_map(|(_, d)| {
            let main = normalize(&d.path.to_string_lossy());
            d.other_copies
                .iter()
                .map(move |c| (key(c), main.clone()))
                .collect::<Vec<_>>()
        })
        .collect();
    for (k, d) in out.iter_mut() {
        if d.sessions == 0
            && let Some((_, main)) = marks.iter().find(|(ck, _)| ck == k)
        {
            d.copy_of = Some(main.clone());
        }
    }
    out.extend(added);
    for (_, d) in out.iter_mut() {
        if let Some(main) = &d.copy_of {
            d.same_date = newest_change(&d.path) == newest_change(Path::new(main));
        }
    }
}

/// A missing project is often a folder that was moved, for example from
/// `E:\Software\Claude\Edita` to `H:\Claude\Edita`. A folder with the same
/// name next to the other projects is taken as its new place.
fn resolve_moved(out: &mut Vec<(String, Detected)>) {
    let mut parents: Vec<PathBuf> = Vec::new();
    for (_, d) in out.iter().filter(|(_, d)| d.issue.is_none()) {
        if let Some(parent) = d.path.parent()
            && !parents
                .iter()
                .any(|p| key(&p.to_string_lossy()) == key(&parent.to_string_lossy()))
        {
            parents.push(parent.to_path_buf());
        }
    }
    let mut i = 0;
    while i < out.len() {
        if out[i].1.issue != Some(Issue::Missing) {
            i += 1;
            continue;
        }
        let Some(name) = out[i].1.path.file_name().map(|n| n.to_os_string()) else {
            i += 1;
            continue;
        };
        let candidates: Vec<PathBuf> = parents
            .iter()
            .map(|p| p.join(&name))
            .filter(|c| c.is_dir())
            .collect();
        // With copies in several places, the one changed most recently wins;
        // the others are reported so the user can check.
        let mut ranked: Vec<(std::time::SystemTime, PathBuf)> = candidates
            .into_iter()
            .map(|c| (newest_change(&c), c))
            .collect();
        ranked.sort_by_key(|r| std::cmp::Reverse(r.0));
        let mut ranked = ranked.into_iter().map(|(_, c)| c);
        let Some(candidate) = ranked.next() else {
            i += 1;
            continue;
        };
        let others: Vec<String> = ranked.map(|c| normalize(&c.to_string_lossy())).collect();
        let ck = key(&candidate.to_string_lossy());
        let old = normalize(&out[i].1.path.to_string_lossy());
        let sessions = out[i].1.sessions;
        if let Some(j) = out.iter().position(|(k, d)| *k == ck && d.issue.is_none()) {
            // The new location is already listed: merge the history into it.
            out[j].1.sessions = out[j].1.sessions.saturating_add(sessions);
            out[j].1.moved_from.push(old);
            for o in others {
                if !out[j].1.other_copies.contains(&o) {
                    out[j].1.other_copies.push(o);
                }
            }
            out.remove(i);
            continue;
        }
        let entry = &mut out[i];
        entry.0 = ck;
        entry.1.path = candidate.clone();
        entry.1.issue = None;
        entry.1.moved_from.push(old);
        entry.1.other_copies = others;
        i += 1;
    }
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

        let found = detect(&home, Some(&claude_json), &[desktop], &[]);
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
    fn moved_projects_are_found_in_their_new_place() {
        let t = TempDir::new("projects-moved");
        let home = t.dir("home");
        let kept = t.dir("new/Kept");
        let moved_new = t.dir("new/Edita");
        let dup_new = t.dir("new/NineZip");
        let s = |p: &Path| p.to_string_lossy().replace('\\', "/");
        let old_edita = t.path().join("old/Edita");
        let old_nine = t.path().join("old/NineZip");
        let claude_json = serde_json::json!({ "projects": {
            s(&kept): {}, s(&dup_new): {}, s(&old_edita): {}, s(&old_nine): {}
        }});
        let found = detect(&home, Some(&claude_json), &[], &[]);
        assert_eq!(found.len(), 3, "old NineZip merged into new NineZip");
        assert!(found.iter().all(|d| d.issue.is_none()));
        let edita = found.iter().find(|d| d.path == moved_new).expect("Edita");
        assert_eq!(
            edita.moved_from,
            vec![normalize(&old_edita.to_string_lossy())]
        );
        let nine = found.iter().find(|d| d.path == dup_new).expect("NineZip");
        assert_eq!(nine.moved_from.len(), 1);
    }

    #[test]
    fn copies_and_backups_are_listed_but_flagged() {
        let t = TempDir::new("projects-copies");
        let home = t.dir("home");
        let a_kept = t.dir("a/Kept");
        let b_kept = t.dir("b/Kept2");
        t.file("a/Edita/old.txt", 1);
        t.file("b/Edita/new.txt", 1);
        let old_file = fs::File::options()
            .write(true)
            .open(t.path().join("a/Edita/old.txt"))
            .expect("open");
        old_file
            .set_modified(
                std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(86_400),
            )
            .expect("set time");
        drop(old_file);
        let s = |p: &Path| p.to_string_lossy().replace('\\', "/");
        let claude_json = serde_json::json!({ "projects": {
            s(&a_kept): {}, s(&b_kept): {}, s(&t.path().join("old/Edita")): {}
        }});
        t.file("Old Backup 2025/Proj/CLAUDE.md", 1);
        t.file("HomeCopy/.claude.json", 1);
        let tool = t.dir("work/My-Backup-Tool");
        session(&t, "tool", "s1", &tool.to_string_lossy());
        let on_disk = vec![
            t.path().join("Old Backup 2025/Proj"),
            t.path().join("HomeCopy"),
        ];
        let found = detect(&home, Some(&claude_json), &[], &on_disk);

        let newer = found
            .iter()
            .find(|d| d.path.ends_with("b/Edita"))
            .expect("newer");
        assert!(newer.copy_of.is_none() && !newer.backup);
        assert_eq!(newer.moved_from.len(), 1);
        let older = found
            .iter()
            .find(|d| d.path.ends_with("a/Edita"))
            .expect("older copy listed");
        assert_eq!(
            older.copy_of.as_deref(),
            Some(normalize(&newer.path.to_string_lossy()).as_str())
        );
        for name in ["Proj", "HomeCopy"] {
            let d = found.iter().find(|d| d.path.ends_with(name)).expect(name);
            assert!(d.backup, "{name} should look like a backup");
        }
        assert!(!older.same_date);
        let tool = found
            .iter()
            .find(|d| d.path.ends_with("My-Backup-Tool"))
            .expect("tool");
        assert!(!tool.backup, "a used project is never a backup by its name");
        assert!(
            found
                .iter()
                .filter(|d| d.path.ends_with("Kept"))
                .all(|d| !d.backup && d.copy_of.is_none())
        );
    }

    #[test]
    fn no_claude_folder_means_no_projects() {
        let t = TempDir::new("projects-empty");
        assert!(detect(t.path(), None, &[], &[]).is_empty());
    }
}
