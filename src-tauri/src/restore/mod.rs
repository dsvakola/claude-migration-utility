//! Restore engine: checks the backup, writes the chosen folders to their
//! (mapped) places on this PC, keeps a copy of every file it replaces, and
//! checks every written file afterwards.

pub mod env;
pub mod journal;
pub mod mapping;
pub mod processes;

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::backup::control::{Control, Emit, Phase, Tracker};
use crate::backup::format::{FILES_DIR, FileEntry, Header, SourceKind};
use crate::backup::verify;
use crate::error::AppError;
use journal::{Entry, Journal};
use mapping::{Mapper, Rule, clean};

/// Settings and instruction files whose paths are updated for the new PC.
const PATH_FILES: [&str; 10] = [
    ".claude.json",
    "settings.json",
    "settings.local.json",
    "claude_desktop_config.json",
    ".mcp.json",
    "installed_plugins.json",
    "known_marketplaces.json",
    "git-worktrees.json",
    "claude.md",
    ".gitconfig",
];
/// Larger files are never rewritten.
const MAX_REWRITE: u64 = 16 << 20;
const MAX_PROBLEMS: usize = 200;

/// A suggested mapping, shown for editing.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleSuggestion {
    pub from: String,
    pub to: String,
    /// "profile" or "drive".
    pub kind: &'static str,
    /// The old drive does not exist on this PC.
    pub missing: bool,
}

/// One backed-up folder or file and where it would go.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourcePlan {
    pub index: u32,
    pub label: String,
    pub group: String,
    pub kind: SourceKind,
    pub from: String,
    pub to: String,
    pub files: u64,
    pub bytes: u64,
    /// Something is already at the target place.
    pub exists: bool,
    /// Why this cannot be restored as mapped (empty when fine).
    pub problem: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestorePlan {
    pub header: Header,
    pub sources: Vec<SourcePlan>,
    pub new_home: String,
    /// Free space of this PC's drives (letter, bytes).
    pub free: Vec<DriveFree>,
    /// False for backups made before sizes were recorded per item.
    pub sizes_known: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DriveFree {
    pub drive: String,
    pub free: u64,
}

/// A drive that may be too full for the chosen items.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpaceIssue {
    pub drive: String,
    pub needed: u64,
    pub free: u64,
    /// The backup does not record sizes per item; the whole backup size is
    /// assumed for each drive.
    pub estimated: bool,
    pub message: String,
}

/// Room kept free on every drive besides the restored files.
const SPACE_MARGIN: u64 = 256 << 20;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreOptions {
    pub sources: Vec<u32>,
    pub rules: Vec<Rule>,
    pub update_paths: bool,
    /// Names of the user variables to set.
    #[serde(default)]
    pub environment: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreReport {
    pub written: u64,
    pub unchanged: u64,
    pub replaced: u64,
    pub bytes: u64,
    pub paths_updated: Vec<String>,
    pub history_renamed: u64,
    pub problems: Vec<String>,
    pub cancelled: bool,
    pub verified: u64,
    /// Variables that were set.
    pub variables: Vec<String>,
    pub journal_dir: String,
    pub duration_ms: u64,
}

fn drive_of(p: &str) -> Option<char> {
    let b = p.as_bytes();
    (b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic())
        .then(|| (b[0] as char).to_ascii_uppercase())
}

fn under(path: &str, root: &str) -> bool {
    let (p, r) = (clean(path).to_lowercase(), clean(root).to_lowercase());
    let r = r.trim_end_matches('\\');
    p == r || p.starts_with(&format!("{r}\\"))
}

/// Suggested mappings: the old user profile to this PC's profile, and each
/// old drive to the same drive (or to a folder on the system drive when
/// this PC has no such drive).
pub fn suggest_rules(
    header: &Header,
    new_home: &str,
    drives: &[char],
    system_drive: char,
) -> Vec<RuleSuggestion> {
    let mut out = vec![RuleSuggestion {
        from: clean(&header.home),
        to: clean(new_home),
        kind: "profile",
        missing: false,
    }];
    let mut letters: Vec<char> = header
        .sources
        .iter()
        .filter(|s| !under(&s.path, &header.home))
        .filter_map(|s| drive_of(&s.path))
        .collect();
    letters.sort_unstable();
    letters.dedup();
    for l in letters {
        let missing = !drives.contains(&l);
        out.push(RuleSuggestion {
            from: format!("{l}:\\"),
            to: if missing {
                format!("{system_drive}:\\Drive {l}")
            } else {
                format!("{l}:\\")
            },
            kind: "drive",
            missing,
        });
    }
    out
}

/// Where each source would go with these rules.
pub fn plan(header: Header, rules: &[Rule], new_home: &str, drives: &[char]) -> RestorePlan {
    let m = Mapper::new(rules);
    let sources = header
        .sources
        .iter()
        .map(|s| {
            let to = m.map_path(&s.path);
            let problem = match drive_of(&to) {
                Some(d) if !drives.contains(&d) => {
                    format!("Drive {d}: is not on this PC. Choose another place.")
                }
                None => "The new place must be a full path such as D:\\Projects.".into(),
                _ => String::new(),
            };
            SourcePlan {
                index: s.index,
                label: s.label.clone(),
                group: s.group.clone(),
                kind: s.kind,
                from: s.path.clone(),
                exists: Path::new(&to).exists(),
                to,
                files: s.files,
                bytes: s.bytes,
                problem,
            }
        })
        .collect::<Vec<SourcePlan>>();
    let sizes_known =
        header.planned_bytes == 0 || sources.iter().any(|s| s.bytes > 0 || s.files > 0);
    let free = drives
        .iter()
        .filter_map(|d| {
            crate::backup::win::free_space(Path::new(&format!("{d}:\\"))).map(|free| DriveFree {
                drive: format!("{d}:"),
                free,
            })
        })
        .collect();
    RestorePlan {
        header,
        sources,
        new_home: clean(new_home),
        free,
        sizes_known,
    }
}

/// Drive letters of this PC.
pub fn this_pc_drives() -> Vec<char> {
    crate::scanner::drives::local_drives()
        .iter()
        .filter_map(|d| drive_of(&d.display().to_string()))
        .collect()
}

/// Drives that may not have room for the chosen items. When the backup
/// has no sizes per item, the whole backup size is assumed for each target
/// drive (an estimate that can be too high).
pub fn space_problems(plan: &RestorePlan, chosen: &[u32]) -> Vec<SpaceIssue> {
    let mut need: Vec<(char, u64)> = Vec::new();
    for s in plan.sources.iter().filter(|s| chosen.contains(&s.index)) {
        let Some(d) = drive_of(&s.to) else { continue };
        let bytes = if plan.sizes_known { s.bytes } else { 0 };
        match need.iter_mut().find(|(x, _)| *x == d) {
            Some((_, b)) => *b += bytes,
            None => need.push((d, bytes)),
        }
    }
    need.sort_unstable();
    let mut out = Vec::new();
    for (d, bytes) in need {
        let needed = if plan.sizes_known {
            bytes
        } else {
            plan.header.planned_bytes
        } + SPACE_MARGIN;
        let Some(free) = plan
            .free
            .iter()
            .find(|f| f.drive.starts_with(d))
            .map(|f| f.free)
        else {
            continue;
        };
        if free < needed {
            let gb = |b: u64| format!("{:.1} GB", b as f64 / f64::from(1u32 << 30));
            out.push(SpaceIssue {
                drive: format!("{d}:"),
                needed,
                free,
                estimated: !plan.sizes_known,
                message: if plan.sizes_known {
                    format!("Drive {d}: has {} free; about {} is needed.", gb(free), gb(needed))
                } else {
                    format!(
                        "Drive {d}: has {} free. This backup holds {} in all; there may not be enough room.",
                        gb(free),
                        gb(plan.header.planned_bytes)
                    )
                },
            });
        }
    }
    out
}

fn should_update_paths(rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel).to_ascii_lowercase();
    PATH_FILES.contains(&name.as_str())
}

/// Maps the Claude Code history folder name in a relative path. The source
/// is either the whole `.claude` folder (`projects/<name>/...`) or its
/// `projects` folder (`<name>/...`). Returns the new relative path and the
/// new folder name when it changed.
fn map_rel(source_path: &str, rel: &str, m: &Mapper) -> (String, Option<String>) {
    let src = clean(source_path).to_lowercase();
    let (prefix, rest) = if src.ends_with("\\.claude") {
        match rel.strip_prefix("projects/") {
            Some(rest) => ("projects/", rest),
            None => return (rel.to_string(), None),
        }
    } else if src.ends_with("\\.claude\\projects") {
        ("", rel)
    } else {
        return (rel.to_string(), None);
    };
    let (name, tail) = rest.split_once('/').unwrap_or((rest, ""));
    let mapped = m.map_project_dir(name);
    if mapped == name {
        return (rel.to_string(), None);
    }
    let joined = if tail.is_empty() {
        format!("{prefix}{mapped}")
    } else {
        format!("{prefix}{mapped}/{tail}")
    };
    (joined, Some(mapped))
}

fn hash_file(path: &Path) -> io::Result<(String, u64)> {
    let mut f = BufReader::with_capacity(1 << 20, File::open(path)?);
    let mut h = blake3::Hasher::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut n = 0u64;
    loop {
        let k = f.read(&mut buf)?;
        if k == 0 {
            break;
        }
        h.update(&buf[..k]);
        n += k as u64;
    }
    Ok((h.finalize().to_hex().to_string(), n))
}

/// Creates the parent folders of `path`, remembering those that are new.
fn make_parents(
    path: &Path,
    created: &mut Vec<String>,
    known: &mut HashSet<PathBuf>,
) -> io::Result<()> {
    let Some(parent) = path.parent() else {
        return Ok(());
    };
    if known.contains(parent) {
        return Ok(());
    }
    let mut missing = Vec::new();
    let mut p = Some(parent);
    while let Some(d) = p {
        if d.exists() {
            break;
        }
        missing.push(d.to_path_buf());
        p = d.parent();
    }
    fs::create_dir_all(parent)?;
    for d in missing.into_iter().rev() {
        created.push(d.display().to_string());
    }
    known.insert(parent.to_path_buf());
    Ok(())
}

struct Ctx<'a> {
    journal: Journal,
    jdir: PathBuf,
    saved_n: u64,
    known_dirs: HashSet<PathBuf>,
    report: RestoreReport,
    /// Written file -> hash of what was written, for the final check.
    written: Vec<(PathBuf, String)>,
    last_save: Instant,
    m: &'a Mapper,
}

impl Ctx<'_> {
    fn problem(&mut self, text: String) {
        if self.report.problems.len() < MAX_PROBLEMS {
            self.report.problems.push(text);
        }
    }

    fn checkpoint(&mut self) {
        if self.last_save.elapsed() > Duration::from_secs(2) {
            let _ = self.journal.save(&self.jdir);
            self.last_save = Instant::now();
        }
    }

    /// Puts `tmp` in place of `target`, keeping a copy of what was there.
    fn place(&mut self, tmp: &Path, target: &Path, modified_ms: u64) -> io::Result<()> {
        let saved = if target.exists() {
            let copy = self.jdir.join("saved").join(self.saved_n.to_string());
            self.saved_n += 1;
            fs::create_dir_all(copy.parent().unwrap_or(&self.jdir))?;
            fs::copy(target, &copy)?;
            self.report.replaced += 1;
            Some(copy.display().to_string())
        } else {
            None
        };
        // Record first, so an interrupted restore can still be undone.
        self.journal.entries.push(Entry {
            target: target.display().to_string(),
            saved,
        });
        fs::rename(tmp, target)?;
        if modified_ms > 0
            && let Ok(f) = File::options().write(true).open(target)
        {
            let _ = f.set_modified(UNIX_EPOCH + Duration::from_millis(modified_ms));
        }
        Ok(())
    }
}

fn tmp_path(target: &Path) -> PathBuf {
    let mut s = target.as_os_str().to_os_string();
    s.push(".cmu-restore-tmp");
    PathBuf::from(s)
}

/// Restores one archive entry. Returns Err only when cancelled.
fn restore_entry(
    entry: &mut impl Read,
    f: &FileEntry,
    target: &Path,
    update_paths: bool,
    ctx: &mut Ctx<'_>,
    ctl: &Control<'_>,
    t: &mut Tracker<'_>,
) -> io::Result<()> {
    // Same content already there: nothing to do.
    if let Ok(meta) = fs::metadata(target) {
        if meta.is_dir() {
            ctx.problem(format!(
                "{}: a folder with this name is in the way",
                target.display()
            ));
            io::copy(entry, &mut io::sink())?;
            return Ok(());
        }
        if meta.len() == f.size
            && !(update_paths && should_update_paths(&f.path))
            && hash_file(target).is_ok_and(|(h, _)| h == f.blake3)
        {
            io::copy(entry, &mut io::sink())?;
            t.bytes(f.size);
            ctx.report.unchanged += 1;
            return Ok(());
        }
    }
    if let Err(e) = make_parents(target, &mut ctx.journal.created_dirs, &mut ctx.known_dirs) {
        ctx.problem(format!(
            "{}: folder could not be created ({e})",
            target.display()
        ));
        io::copy(entry, &mut io::sink())?;
        return Ok(());
    }
    let tmp = tmp_path(target);
    let rewrite = update_paths && should_update_paths(&f.path) && f.size <= MAX_REWRITE;

    let mut hasher = blake3::Hasher::new();
    let mut content: Vec<u8> = Vec::new();
    let mut out = if rewrite {
        None
    } else {
        match File::create(&tmp) {
            Ok(file) => Some(BufWriter::with_capacity(1 << 20, file)),
            Err(e) => {
                ctx.problem(format!("{}: could not be written ({e})", target.display()));
                io::copy(entry, &mut io::sink())?;
                return Ok(());
            }
        }
    };
    let mut buf = vec![0u8; 256 * 1024];
    let mut write_err: Option<io::Error> = None;
    loop {
        ctl.wait()?;
        let n = entry.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        t.bytes(n as u64);
        match out.as_mut() {
            Some(w) if write_err.is_none() => {
                if let Err(e) = w.write_all(&buf[..n]) {
                    write_err = Some(e);
                }
            }
            Some(_) => {}
            None => content.extend_from_slice(&buf[..n]),
        }
    }
    if let Some(w) = out.take()
        && write_err.is_none()
        && let Err(e) = w
            .into_inner()
            .map_err(|e| e.into_error())
            .and_then(|f| f.sync_all())
    {
        write_err = Some(e);
    }
    if let Some(e) = write_err {
        let _ = fs::remove_file(&tmp);
        ctx.problem(format!("{}: could not be written ({e})", target.display()));
        return Ok(());
    }
    if hasher.finalize().to_hex().as_str() != f.blake3 {
        let _ = fs::remove_file(&tmp);
        ctx.problem(format!(
            "{}: damaged in the backup, not restored",
            target.display()
        ));
        return Ok(());
    }

    let written_hash = if rewrite {
        let new_text = std::str::from_utf8(&content)
            .ok()
            .and_then(|s| ctx.m.map_text(s));
        if new_text.is_some() {
            ctx.report.paths_updated.push(target.display().to_string());
        }
        let bytes = new_text.map(String::into_bytes).unwrap_or(content);
        if fs::read(target).is_ok_and(|old| old == bytes) {
            ctx.report.unchanged += 1;
            return Ok(());
        }
        if let Err(e) = journal::write_atomic(&tmp, &bytes) {
            let _ = fs::remove_file(&tmp);
            ctx.problem(format!("{}: could not be written ({e})", target.display()));
            return Ok(());
        }
        blake3::hash(&bytes).to_hex().to_string()
    } else {
        f.blake3.clone()
    };

    if let Err(e) = ctx.place(&tmp, target, f.modified_ms) {
        let _ = fs::remove_file(&tmp);
        ctx.problem(format!(
            "{}: could not be put in place ({e})",
            target.display()
        ));
        return Ok(());
    }
    ctx.report.written += 1;
    ctx.report.bytes += f.size;
    ctx.written.push((target.to_path_buf(), written_hash));
    ctx.checkpoint();
    Ok(())
}

/// Restores the chosen sources of `backup`. The restore record is kept in
/// a new folder under `journal_root`.
pub fn restore(
    backup: &Path,
    opts: &RestoreOptions,
    journal_root: &Path,
    env_key: &str,
    ctl: &Control<'_>,
    emit: Emit<'_>,
) -> Result<RestoreReport, AppError> {
    let started = Instant::now();
    let header = verify::read_header(backup)?;
    let mut t = Tracker::new(emit, Phase::Verifying, 0, 0);

    // 1. Check the whole backup before anything is written.
    let (check, manifest) = verify::verify_full(backup, ctl, &mut t).map_err(|e| {
        if ctl.cancelled() {
            AppError::Message("The restore was cancelled. Nothing was changed.".into())
        } else {
            e
        }
    })?;
    let manifest = match manifest {
        Some(m) if check.ok => m,
        _ => {
            let first = check.problems.first().cloned().unwrap_or_default();
            return Err(AppError::Message(format!(
                "The backup file has problems, so nothing was restored. {first}"
            )));
        }
    };

    let m = Mapper::new(&opts.rules);
    let wanted: HashSet<u32> = opts.sources.iter().copied().collect();
    let sources: HashMap<u32, &crate::backup::format::SourceInfo> = header
        .sources
        .iter()
        .filter(|s| wanted.contains(&s.index))
        .map(|s| (s.index, s))
        .collect();
    let files: HashMap<String, &FileEntry> = manifest
        .files
        .iter()
        .filter(|f| sources.contains_key(&f.source) && !f.incomplete)
        .map(|f| (crate::backup::format::entry_name(f.source, &f.path), f))
        .collect();
    let total_bytes: u64 = files.values().map(|f| f.size).sum();

    let (created_local, stamp) = crate::backup::win::local_time();
    let mut id = stamp.clone();
    let mut n = 2;
    while journal_root.join(&id).exists() {
        id = format!("{stamp}_{n}");
        n += 1;
    }
    let jdir = journal_root.join(&id);
    fs::create_dir_all(&jdir)
        .map_err(|e| AppError::io("create the restore record folder", &jdir, e))?;
    let mut ctx = Ctx {
        journal: Journal {
            id,
            backup: backup.display().to_string(),
            created_local,
            source_computer: header.computer_name.clone(),
            finished: false,
            undone: false,
            entries: Vec::new(),
            created_dirs: Vec::new(),
            env: Vec::new(),
            env_key: env_key.to_string(),
        },
        jdir: jdir.clone(),
        saved_n: 0,
        known_dirs: HashSet::new(),
        report: RestoreReport {
            journal_dir: jdir.display().to_string(),
            ..RestoreReport::default()
        },
        written: Vec::new(),
        last_save: Instant::now(),
        m: &m,
    };
    ctx.journal.save(&jdir)?;

    // 2. Write the files.
    t.start(Phase::Writing, files.len() as u64, total_bytes);
    let file = File::open(backup).map_err(|e| AppError::io("open", backup, e))?;
    let mut archive = tar::Archive::new(lz4_flex::frame::FrameDecoder::new(
        BufReader::with_capacity(1 << 20, file),
    ));
    let mut renamed: HashSet<String> = HashSet::new();
    let outcome: io::Result<()> = (|| {
        for entry in archive.entries()? {
            let mut entry = entry?;
            let name = entry.path()?.to_string_lossy().replace('\\', "/");
            if !name.starts_with(&format!("{FILES_DIR}/")) {
                continue;
            }
            let Some(f) = files.get(&name).copied() else {
                continue;
            };
            let Some(src) = sources.get(&f.source) else {
                continue;
            };
            let root = m.map_path(&src.path);
            let target = if src.kind == SourceKind::File {
                PathBuf::from(&root)
            } else {
                let (rel, new_name) = map_rel(&src.path, &f.path, &m);
                if let Some(dir) = new_name {
                    renamed.insert(dir);
                }
                Path::new(&root).join(rel.replace('/', "\\"))
            };
            t.current(&target.display().to_string());
            restore_entry(
                &mut entry,
                f,
                &target,
                opts.update_paths,
                &mut ctx,
                ctl,
                &mut t,
            )?;
            t.file_done();
        }
        Ok(())
    })();
    ctx.report.history_renamed = renamed.len() as u64;
    if let Err(e) = outcome {
        if ctl.cancelled() {
            ctx.report.cancelled = true;
        } else {
            ctx.problem(format!("The backup could not be read to the end ({e})."));
        }
    }

    // 3. Check every written file.
    if !ctx.report.cancelled {
        let total: u64 = ctx.written.len() as u64;
        t.start(Phase::Verifying, total, total);
        let written = std::mem::take(&mut ctx.written);
        for (path, expected) in &written {
            if ctl.wait().is_err() {
                break;
            }
            t.current(&path.display().to_string());
            match hash_file(path) {
                Ok((h, _)) if &h == expected => ctx.report.verified += 1,
                Ok(_) => ctx.problem(format!("{}: changed after it was written", path.display())),
                Err(e) => ctx.problem(format!("{}: could not be read back ({e})", path.display())),
            }
            t.file_done();
            t.bytes(1);
        }
        t.send();
    }

    // 4. User variables, last: only when the files are in place.
    if !ctx.report.cancelled && !opts.environment.is_empty() {
        let (changes, problems) = env::apply(&header.environment, &opts.environment, &m, env_key);
        ctx.report.variables = changes.iter().map(|c| c.name.clone()).collect();
        for p in problems {
            ctx.problem(p);
        }
        if !changes.is_empty() && env_key == env::USER_ENV_KEY {
            env::announce();
        }
        ctx.journal.env = changes;
    }

    ctx.journal.finished = !ctx.report.cancelled;
    ctx.journal.save(&jdir)?;
    ctx.report.duration_ms = started.elapsed().as_millis() as u64;
    Ok(ctx.report)
}

#[cfg(test)]
mod tests;
