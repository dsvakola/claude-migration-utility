//! Lists the files to back up from the selected sources.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use super::control::{Control, Tracker};
use super::format::{Skipped, SourceInfo, SourceKind};
use crate::scanner::rules;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedFile {
    pub source: u32,
    pub abs: PathBuf,
    /// Relative to the source, with forward slashes.
    pub rel: String,
    pub size: u64,
}

#[derive(Debug, Default)]
pub struct Plan {
    pub files: Vec<PlannedFile>,
    pub skipped: Vec<Skipped>,
    pub bytes: u64,
}

fn path_key(p: &Path) -> String {
    p.to_string_lossy().replace('/', "\\").to_lowercase()
}

/// Walks every source. A file reached through two sources (a folder inside
/// another selected folder) is listed once. Paths in `avoid` (the backup
/// file being written) are never listed. Symbolic links and junctions are
/// not followed.
pub fn plan(
    sources: &[SourceInfo],
    avoid: &[PathBuf],
    ctl: &Control<'_>,
    t: &mut Tracker<'_>,
) -> Result<Plan, ()> {
    let avoid: Vec<String> = avoid.iter().map(|p| path_key(p)).collect();
    let mut seen: HashSet<String> = HashSet::new();
    let mut plan = Plan::default();

    let mut add = |plan: &mut Plan, source: u32, abs: PathBuf, rel: String, size: u64| {
        let k = path_key(&abs);
        if avoid.contains(&k) || !seen.insert(k) {
            return;
        }
        plan.bytes += size;
        plan.files.push(PlannedFile {
            source,
            abs,
            rel,
            size,
        });
    };

    for s in sources {
        let root = PathBuf::from(&s.path);
        let meta = match fs::symlink_metadata(&root) {
            Ok(m) => m,
            Err(e) => {
                plan.skipped.push(Skipped {
                    path: s.path.clone(),
                    reason: format!("not found ({e})"),
                });
                continue;
            }
        };
        if meta.file_type().is_symlink() {
            plan.skipped.push(Skipped {
                path: s.path.clone(),
                reason: "is a link to another place (not followed)".into(),
            });
            continue;
        }
        if s.kind == SourceKind::File || meta.is_file() {
            let name = root
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "file".into());
            add(&mut plan, s.index, root, name, meta.len());
            continue;
        }

        let mut stack: Vec<(PathBuf, String)> = vec![(root, String::new())];
        while let Some((dir, rel_dir)) = stack.pop() {
            ctl.wait().map_err(|_| ())?;
            t.at(&dir);
            let entries = match fs::read_dir(&dir) {
                Ok(e) => e,
                Err(e) => {
                    plan.skipped.push(Skipped {
                        path: dir.display().to_string(),
                        reason: format!("folder could not be read ({e})"),
                    });
                    continue;
                }
            };
            for entry in entries.flatten() {
                let Ok(ft) = entry.file_type() else { continue };
                if ft.is_symlink() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                let rel = if rel_dir.is_empty() {
                    name.clone()
                } else {
                    format!("{rel_dir}/{name}")
                };
                if ft.is_dir() {
                    if s.skip_rebuildable && rules::project_excluded_dir(&dir, &name) {
                        continue;
                    }
                    stack.push((entry.path(), rel));
                } else {
                    let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                    add(&mut plan, s.index, entry.path(), rel, size);
                }
            }
        }
    }
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backup::control::{BackupProgress, Phase};
    use crate::testutil::TempDir;
    use std::sync::atomic::AtomicBool;

    fn src(index: u32, path: &Path, kind: SourceKind, skip: bool) -> SourceInfo {
        SourceInfo {
            index,
            id: format!("s{index}"),
            group: "projects".into(),
            label: path.display().to_string(),
            path: path.display().to_string(),
            kind,
            skip_rebuildable: skip,
            files: 0,
            bytes: 0,
        }
    }

    fn run(sources: &[SourceInfo], avoid: &[PathBuf]) -> Plan {
        let (c, p) = (AtomicBool::new(false), AtomicBool::new(false));
        let ctl = Control::new(&c, &p);
        let mut emit = |_: &BackupProgress| {};
        let mut t = Tracker::new(&mut emit, Phase::Preparing, 0, 0);
        plan(sources, avoid, &ctl, &mut t).expect("plan")
    }

    #[test]
    fn lists_files_skips_rebuildable_and_duplicates() {
        let t = TempDir::new("plan");
        t.file("proj/src/main.rs", 10);
        t.file("proj/node_modules/x/index.js", 99);
        t.file("proj/inner/note.md", 5);
        let logo = t.file("logo.png", 7);
        let out = t.path().join("proj/backup.vsab.partial");
        std::fs::write(&out, b"x").expect("write");
        let sources = vec![
            src(0, &t.path().join("proj"), SourceKind::Folder, true),
            src(1, &t.path().join("proj/inner"), SourceKind::Folder, false),
            src(2, &logo, SourceKind::File, false),
            src(3, &t.path().join("gone"), SourceKind::Folder, false),
        ];
        let p = run(&sources, &[out]);
        let mut rels: Vec<(u32, String)> =
            p.files.iter().map(|f| (f.source, f.rel.clone())).collect();
        rels.sort();
        assert_eq!(
            rels,
            vec![
                (0, "inner/note.md".to_string()),
                (0, "src/main.rs".to_string()),
                (2, "logo.png".to_string()),
            ]
        );
        assert_eq!(p.bytes, 22);
        assert_eq!(p.skipped.len(), 1);
        assert!(p.skipped[0].reason.starts_with("not found"));
    }
}
