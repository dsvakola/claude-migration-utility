//! Finds everything that makes up the Claude environment on this PC.

pub mod drives;
pub mod projects;
pub mod registry;
pub mod rules;
pub mod tools;
pub mod walk;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;

use rules::{Advice, CREDENTIAL_NOTE, Rule};
use walk::{Cancelled, Measure, Progress, Snapshot};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ItemKind {
    File,
    Folder,
    Tool,
    Variable,
}

/// One row of the scan tree.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanItem {
    pub id: String,
    pub label: String,
    pub path: String,
    pub kind: ItemKind,
    pub advice: Advice,
    /// Default check-box state.
    pub selected: bool,
    /// The user cannot change the check box (sign-in data, missing folders).
    pub locked: bool,
    pub note: String,
    pub size_bytes: u64,
    pub file_count: u64,
    pub excluded_bytes: u64,
    pub excluded_count: u64,
    pub excluded_names: Vec<String>,
    pub unreadable: u64,
    pub missing: bool,
    pub user_added: bool,
    pub children: Vec<ScanItem>,
    /// Rebuildable folders (node_modules, target, ...) are left out when
    /// this item is backed up.
    #[serde(skip)]
    pub skip_rebuildable: bool,
    /// For a duplicate project folder: the id of the main copy.
    pub copy_of: Option<String>,
}

impl ScanItem {
    fn new(id: String, label: String, path: String, kind: ItemKind, rule: Rule) -> Self {
        let locked = rule.advice == Advice::Credential;
        Self {
            id,
            label,
            path,
            kind,
            advice: rule.advice,
            selected: rule.advice == Advice::Include,
            locked,
            note: rule.note.to_string(),
            size_bytes: 0,
            file_count: 0,
            excluded_bytes: 0,
            excluded_count: 0,
            excluded_names: Vec::new(),
            unreadable: 0,
            missing: false,
            user_added: false,
            children: Vec::new(),
            skip_rebuildable: false,
            copy_of: None,
        }
    }

    fn apply(&mut self, m: Measure) {
        self.size_bytes = m.bytes;
        self.file_count = m.files;
        self.excluded_bytes = m.excluded_bytes;
        self.excluded_count = m.excluded_files;
        self.excluded_names = m.excluded_names;
        self.unreadable = m.unreadable;
    }

    fn mark_missing(&mut self, note: &str) {
        self.missing = true;
        self.selected = false;
        self.locked = true;
        self.note = note.to_string();
    }

    fn sum_children(&mut self) {
        self.size_bytes = self.children.iter().map(|c| c.size_bytes).sum();
        self.file_count = self.children.iter().map(|c| c.file_count).sum();
        self.unreadable = self.children.iter().map(|c| c.unreadable).sum();
        self.selected = self.children.iter().any(|c| c.selected);
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanGroup {
    pub id: &'static str,
    pub label: &'static str,
    pub description: String,
    pub items: Vec<ScanItem>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanReport {
    pub computer_name: String,
    pub user_name: String,
    pub home: String,
    pub scanned_at_ms: u64,
    pub duration_ms: u64,
    pub groups: Vec<ScanGroup>,
}

/// Progress message sent to the UI.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanProgress {
    pub step: u32,
    pub total_steps: u32,
    pub phase: String,
    pub path: String,
    pub files: u64,
    pub bytes: u64,
}

impl From<&Snapshot<'_>> for ScanProgress {
    fn from(s: &Snapshot<'_>) -> Self {
        Self {
            step: s.step,
            total_steps: s.total_steps,
            phase: s.phase.to_string(),
            path: s.path.display().to_string(),
            files: s.files,
            bytes: s.bytes,
        }
    }
}

/// Where to look. Built from the environment in the app, from temp folders in tests.
#[derive(Debug, Clone)]
pub struct Roots {
    pub home: PathBuf,
    pub appdata: PathBuf,
    pub local_appdata: PathBuf,
    pub extra_paths: Vec<String>,
    /// Detect installed tools and user environment variables, and search
    /// every local drive for projects.
    pub system: bool,
    /// Folders searched for projects when `system` is false (tests).
    pub search_roots: Vec<PathBuf>,
}

impl Roots {
    pub fn from_env(extra_paths: Vec<String>) -> Option<Self> {
        let get = |name: &str| std::env::var_os(name).map(PathBuf::from);
        Some(Self {
            home: get("USERPROFILE")?,
            appdata: get("APPDATA")?,
            local_appdata: get("LOCALAPPDATA")?,
            extra_paths,
            system: true,
            search_roots: Vec::new(),
        })
    }
}

const TOTAL_STEPS: u32 = 6;

fn id(group: &str, path: &Path) -> String {
    format!("{group}:{}", path.display()).to_lowercase()
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

fn kind_of(path: &Path) -> ItemKind {
    if path.is_dir() {
        ItemKind::Folder
    } else {
        ItemKind::File
    }
}

/// Lists a folder's direct entries, sorted by name.
fn entries(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .map(|rd| rd.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    v.sort_by_key(|p| file_name(p).to_lowercase());
    v
}

/// A folder whose entries are classified one by one (`.claude`, Claude Desktop data).
fn classified_folder(
    group: &'static str,
    dir: &Path,
    label: String,
    note: &str,
    classify: fn(&str) -> Rule,
    p: &mut Progress<'_>,
) -> Result<ScanItem, Cancelled> {
    let mut parent = ScanItem::new(
        id(group, dir),
        label,
        dir.display().to_string(),
        ItemKind::Folder,
        Rule {
            advice: Advice::Include,
            note: "",
        },
    );
    parent.note = note.to_string();
    for entry in entries(dir) {
        let rule = classify(&file_name(&entry));
        let mut item = ScanItem::new(
            id(group, &entry),
            file_name(&entry),
            entry.display().to_string(),
            kind_of(&entry),
            rule,
        );
        item.apply(walk::measure(&entry, &walk::no_exclusions, p)?);
        parent.children.push(item);
    }
    parent.sum_children();
    Ok(parent)
}

fn claude_code_group(home: &Path, p: &mut Progress<'_>) -> Result<ScanGroup, Cancelled> {
    let dir = home.join(".claude");
    let mut items = Vec::new();
    if dir.is_dir() {
        items.push(classified_folder(
            "claude-code",
            &dir,
            ".claude".into(),
            "Claude Code settings, standing instructions, skills, plugins and history",
            rules::claude_code_entry,
            p,
        )?);
    } else {
        let mut missing = ScanItem::new(
            id("claude-code", &dir),
            ".claude".into(),
            dir.display().to_string(),
            ItemKind::Folder,
            Rule {
                advice: Advice::Include,
                note: "",
            },
        );
        missing.mark_missing("Not found. Claude Code has not been used on this PC.");
        items.push(missing);
    }
    let state = home.join(".claude.json");
    if state.is_file() {
        let mut item = ScanItem::new(
            id("claude-code", &state),
            ".claude.json".into(),
            state.display().to_string(),
            ItemKind::File,
            Rule {
                advice: Advice::Include,
                note: "MCP servers, project trust and preferences",
            },
        );
        item.apply(walk::measure(&state, &walk::no_exclusions, p)?);
        items.push(item);
    }
    Ok(ScanGroup {
        id: "claude-code",
        label: "Claude Code",
        description: "Standing instructions, settings, skills, plugins and session history".into(),
        items,
    })
}

/// Candidate Claude Desktop data folders, in order of preference.
pub fn desktop_data_dirs(appdata: &Path, local: &Path) -> Vec<(PathBuf, &'static str)> {
    let has_config = |d: &Path| {
        d.join("claude_desktop_config.json").is_file() || d.join("config.json").is_file()
    };
    let mut out = Vec::new();
    for entry in entries(&local.join("Claude-Data")) {
        if entry.is_dir() && has_config(&entry) {
            out.push((entry, "Claude Desktop data"));
        }
    }
    for pkg in entries(&local.join("Packages")) {
        if file_name(&pkg).starts_with("Claude_") {
            let d = pkg.join("LocalCache").join("Roaming").join("Claude");
            if has_config(&d) {
                out.push((d, "Claude Desktop data (Microsoft Store)"));
            }
        }
    }
    let classic = appdata.join("Claude");
    if has_config(&classic) {
        out.push((classic, "Claude Desktop data"));
    }
    out
}

fn desktop_variant(local: &Path) -> &'static str {
    let store = entries(&local.join("Packages"))
        .iter()
        .any(|p| file_name(p).starts_with("Claude_"));
    if store {
        "Microsoft Store version"
    } else if local.join("AnthropicClaude").is_dir() {
        "Standard installer version"
    } else {
        "Not installed"
    }
}

fn desktop_group(roots: &Roots, p: &mut Progress<'_>) -> Result<ScanGroup, Cancelled> {
    let mut items = Vec::new();
    for (dir, label) in desktop_data_dirs(&roots.appdata, &roots.local_appdata) {
        items.push(classified_folder(
            "claude-desktop",
            &dir,
            label.to_string(),
            "Desktop settings, MCP servers, extensions and Cowork/Code sessions",
            rules::desktop_entry,
            p,
        )?);
    }
    Ok(ScanGroup {
        id: "claude-desktop",
        label: "Claude Desktop",
        description: format!(
            "{}. Caches and downloaded program files are skipped",
            desktop_variant(&roots.local_appdata)
        ),
        items,
    })
}

fn projects_group(
    roots: &Roots,
    claude_json: Option<&serde_json::Value>,
    skip_under: &[PathBuf],
    p: &mut Progress<'_>,
) -> Result<ScanGroup, Cancelled> {
    let drives = if roots.system {
        drives::local_drives()
    } else {
        roots.search_roots.clone()
    };
    let on_disk = drives::search(&drives, &roots.home, skip_under, p)?;
    let mut items = Vec::new();
    for d in projects::detect(&roots.home, claude_json, skip_under, &on_disk) {
        let path_text = d.path.display().to_string();
        let mut item = ScanItem::new(
            id("projects", &d.path),
            path_text.clone(),
            path_text,
            ItemKind::Folder,
            Rule {
                advice: Advice::Include,
                note: "",
            },
        );
        match d.issue {
            Some(projects::Issue::Missing) => {
                item.mark_missing(
                    "Folder not found (deleted, moved, or on a drive that is not connected)",
                );
            }
            Some(projects::Issue::TooBroad) => {
                item.advice = Advice::Optional;
                item.selected = false;
                item.locked = true;
                item.note =
                    "Too broad to copy as a project (a whole drive or the user profile)".into();
            }
            None => {
                item.apply(walk::measure(&d.path, &rules::project_excluded_dir, p)?);
                item.skip_rebuildable = true;
                let mut note = match d.sessions {
                    0 if d.on_disk => {
                        "Found on disk (has CLAUDE.md, .claude or .mcp.json); no sessions"
                            .to_string()
                    }
                    0 => "Project folder".to_string(),
                    1 => "1 session".to_string(),
                    n => format!("{n} sessions"),
                };
                if let Some(first) = d.moved_from.first() {
                    note.push_str(&format!("; moved from {first}"));
                    if d.moved_from.len() > 1 {
                        note.push_str(&format!(" (+{} more)", d.moved_from.len() - 1));
                    }
                }
                if let Some(copy) = d.other_copies.first() {
                    note.push_str(&format!("; another copy is at {copy}"));
                }
                if !d.nested.is_empty() {
                    note.push_str(&format!(", includes {} sub-project(s)", d.nested.len()));
                }
                if !item.excluded_names.is_empty() {
                    note.push_str(&format!("; skips {}", item.excluded_names.join(", ")));
                }
                // Copies and old backups are listed but left unticked.
                let flag = if let Some(main) = &d.copy_of {
                    Some(if d.same_date {
                        format!("Duplicate of {main} (same file dates; tick the one you use)")
                    } else {
                        format!("Older copy of {main}")
                    })
                } else if d.backup {
                    Some("Looks like a backup copy".to_string())
                } else {
                    None
                };
                item.copy_of = d
                    .copy_of
                    .as_ref()
                    .map(|main| id("projects", Path::new(main)));
                if let Some(flag) = flag {
                    item.advice = Advice::Optional;
                    item.selected = false;
                    note = format!("{flag}; {note}");
                }
                item.note = note;
            }
        }
        items.push(item);
    }
    Ok(ScanGroup {
        id: "projects",
        label: "Project folders",
        description: "Folders used with Claude, from your history and from a search of every local drive. Rebuildable folders such as node_modules and target are skipped".into(),
        items,
    })
}

/// Absolute Windows paths mentioned in a text (e.g. `E:\Software\Claude\logo.png`).
pub fn paths_in_text(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let bytes = text.as_bytes();
    let stop = |c: char| c.is_whitespace() || "`'\"*<>|()[]{},;".contains(c);
    for (i, _) in text.match_indices(":\\") {
        if i == 0
            || !bytes[i - 1].is_ascii_alphabetic()
            || (i >= 2 && bytes[i - 2].is_ascii_alphanumeric())
        {
            continue;
        }
        let rest = &text[i - 1..];
        let end = rest.find(stop).unwrap_or(rest.len());
        let candidate = rest[..end].trim_end_matches(['.', ':', '\\']);
        if candidate.len() > 3 && !out.iter().any(|o| o.eq_ignore_ascii_case(candidate)) {
            out.push(candidate.to_string());
        }
    }
    out
}

fn assets_group(
    roots: &Roots,
    covered: &[String],
    p: &mut Progress<'_>,
) -> Result<ScanGroup, Cancelled> {
    let is_covered = |path: &str| {
        let k = projects::key(path);
        covered
            .iter()
            .any(|c| k == *c || projects::is_inside(&k, c))
    };
    let mut items: Vec<ScanItem> = Vec::new();
    let claude_md = roots.home.join(".claude").join("CLAUDE.md");
    let text = fs::read_to_string(&claude_md).unwrap_or_default();
    for raw in paths_in_text(&text) {
        let path = PathBuf::from(&raw);
        // Only files are suggested: a mentioned folder may be a whole drive of projects.
        if !path.is_file() || is_covered(&raw) {
            continue;
        }
        let mut item = ScanItem::new(
            id("assets", &path),
            file_name(&path),
            raw.clone(),
            ItemKind::File,
            Rule {
                advice: Advice::Include,
                note: "Mentioned in your standing instructions",
            },
        );
        item.apply(walk::measure(&path, &walk::no_exclusions, p)?);
        items.push(item);
    }
    for raw in &roots.extra_paths {
        let path = PathBuf::from(raw);
        let item_id = id("assets", &path);
        if let Some(existing) = items.iter_mut().find(|i| i.id == item_id) {
            existing.user_added = true;
            continue;
        }
        let mut item = ScanItem::new(
            item_id,
            file_name(&path),
            raw.clone(),
            kind_of(&path),
            Rule {
                advice: Advice::Include,
                note: "Added by you",
            },
        );
        item.user_added = true;
        if path.exists() {
            item.apply(walk::measure(&path, &rules::project_excluded_dir, p)?);
            item.skip_rebuildable = true;
            if is_covered(raw) {
                item.note = "Added by you (already inside another selected folder)".into();
            }
        } else {
            item.mark_missing("Added by you, but not found now");
            item.locked = false;
        }
        items.push(item);
    }
    Ok(ScanGroup {
        id: "assets",
        label: "Shared files and folders",
        description:
            "Files used by several projects, such as logos. Add more with Add folder or Add file"
                .into(),
        items,
    })
}

fn tools_group(roots: &Roots) -> ScanGroup {
    let items = if roots.system {
        tools::detect(&roots.home, &roots.local_appdata)
            .into_iter()
            .map(|t| {
                let rule = if t.found {
                    Rule {
                        advice: Advice::Include,
                        note: "",
                    }
                } else {
                    Rule {
                        advice: Advice::Optional,
                        note: "Not installed on this PC",
                    }
                };
                let mut item = ScanItem::new(
                    format!("tools:{}", t.id),
                    t.name.to_string(),
                    t.path
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default(),
                    ItemKind::Tool,
                    rule,
                );
                if t.found {
                    item.note = match &t.version {
                        Some(v) => format!("Version {v}; will be installed on the new PC"),
                        None => "Installed; will be installed on the new PC".into(),
                    };
                }
                item
            })
            .collect()
    } else {
        Vec::new()
    };
    ScanGroup {
        id: "tools",
        label: "Developer tools",
        description: "Only the list is saved. The tools are installed fresh on the new PC".into(),
        items,
    }
}

fn is_sensitive(name: &str) -> bool {
    let n = name.to_ascii_uppercase();
    ["KEY", "TOKEN", "SECRET", "PASSWORD", "PASSWD", "CREDENTIAL"]
        .iter()
        .any(|w| n.contains(w))
}

fn is_relevant_variable(name: &str) -> bool {
    let n = name.to_ascii_uppercase();
    matches!(
        n.as_str(),
        "PATH" | "PNPM_HOME" | "CARGO_HOME" | "RUSTUP_HOME"
    ) || n.contains("CLAUDE")
        || n.contains("ANTHROPIC")
        || n.contains("MCP")
}

fn git_and_env_group(roots: &Roots, p: &mut Progress<'_>) -> Result<ScanGroup, Cancelled> {
    let mut items = Vec::new();
    let gitconfig = roots.home.join(".gitconfig");
    if gitconfig.is_file() {
        let mut item = ScanItem::new(
            id("system", &gitconfig),
            ".gitconfig".into(),
            gitconfig.display().to_string(),
            ItemKind::File,
            Rule {
                advice: Advice::Include,
                note: "Git name, e-mail and settings",
            },
        );
        item.apply(walk::measure(&gitconfig, &walk::no_exclusions, p)?);
        items.push(item);
    }
    let git_credentials = roots.home.join(".git-credentials");
    if git_credentials.is_file() {
        items.push(ScanItem::new(
            id("system", &git_credentials),
            ".git-credentials".into(),
            git_credentials.display().to_string(),
            ItemKind::File,
            Rule {
                advice: Advice::Credential,
                note: CREDENTIAL_NOTE,
            },
        ));
    }
    if roots.system {
        let mut vars = registry::string_values(registry::HKEY_CURRENT_USER, "Environment");
        vars.sort_by_key(|(n, _)| n.to_ascii_uppercase());
        for (name, value) in vars.into_iter().filter(|(n, _)| is_relevant_variable(n)) {
            let sensitive = is_sensitive(&name);
            let rule = if sensitive {
                Rule {
                    advice: Advice::Credential,
                    note: CREDENTIAL_NOTE,
                }
            } else {
                Rule {
                    advice: Advice::Optional,
                    note: "",
                }
            };
            let mut item = ScanItem::new(
                format!("env:{}", name.to_lowercase()),
                format!("{name} (user variable)"),
                String::new(),
                ItemKind::Variable,
                rule,
            );
            if !sensitive {
                item.note = value;
            }
            items.push(item);
        }
    }
    Ok(ScanGroup {
        id: "system",
        label: "Git identity and environment",
        description:
            "Optional. Variables are shown for review before they are applied on the new PC".into(),
        items,
    })
}

/// Runs the full scan. `emit` receives progress snapshots; `cancel` stops it.
pub fn scan(
    roots: &Roots,
    cancel: &AtomicBool,
    emit: &mut dyn FnMut(&Snapshot<'_>),
) -> Result<ScanReport, Cancelled> {
    let started = Instant::now();
    let mut p = Progress::new(cancel, emit);
    let claude_dir = roots.home.join(".claude");

    p.phase(1, TOTAL_STEPS, "Claude Code", &claude_dir)?;
    let claude_code = claude_code_group(&roots.home, &mut p)?;

    p.phase(2, TOTAL_STEPS, "Claude Desktop", &roots.local_appdata)?;
    let desktop = desktop_group(roots, &mut p)?;

    p.phase(3, TOTAL_STEPS, "Project folders", &roots.home)?;
    let claude_json: Option<serde_json::Value> =
        fs::read_to_string(roots.home.join(".claude.json"))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok());
    let desktop_dirs: Vec<PathBuf> = desktop
        .items
        .iter()
        .map(|i| PathBuf::from(&i.path))
        .collect();
    let projects = projects_group(roots, claude_json.as_ref(), &desktop_dirs, &mut p)?;

    p.phase(4, TOTAL_STEPS, "Shared files", &roots.home)?;
    let covered: Vec<String> = projects
        .items
        .iter()
        .filter(|i| !i.missing && !i.locked)
        .map(|i| projects::key(&i.path))
        .chain(std::iter::once(projects::key(
            &claude_dir.to_string_lossy(),
        )))
        .collect();
    let assets = assets_group(roots, &covered, &mut p)?;

    p.phase(5, TOTAL_STEPS, "Developer tools", &roots.home)?;
    let tools = tools_group(roots);

    p.phase(6, TOTAL_STEPS, "Git identity and environment", &roots.home)?;
    let system = git_and_env_group(roots, &mut p)?;
    p.check()?;

    Ok(ScanReport {
        computer_name: std::env::var("COMPUTERNAME").unwrap_or_default(),
        user_name: std::env::var("USERNAME").unwrap_or_default(),
        home: roots.home.display().to_string(),
        scanned_at_ms: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
            .unwrap_or(0),
        duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        groups: vec![claude_code, desktop, projects, assets, tools, system],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    fn roots(t: &TempDir, extra: Vec<String>) -> Roots {
        Roots {
            home: t.path().join("home"),
            appdata: t.path().join("home/AppData/Roaming"),
            local_appdata: t.path().join("home/AppData/Local"),
            extra_paths: extra,
            system: false,
            search_roots: vec![t.path().join("work")],
        }
    }

    fn run(r: &Roots) -> ScanReport {
        let cancel = AtomicBool::new(false);
        let mut emit = |_: &Snapshot<'_>| {};
        scan(r, &cancel, &mut emit).expect("scan")
    }

    fn group<'a>(r: &'a ScanReport, id: &str) -> &'a ScanGroup {
        r.groups.iter().find(|g| g.id == id).expect("group")
    }

    /// Builds a small but realistic Claude environment in a temp folder.
    fn fake_pc(t: &TempDir) -> PathBuf {
        let project = t.dir("work/MyApp");
        t.file("work/MyApp/src/main.rs", 100);
        t.file("work/MyApp/Cargo.toml", 10);
        t.file("work/MyApp/target/debug/app.exe", 5_000);
        t.file("work/MyApp/node_modules/x/index.js", 700);
        let logo = t.file("assets/logo.png", 64);

        t.text(
            "home/.claude/CLAUDE.md",
            &format!(
                "Use the logo: `{}` and folder {}",
                logo.display(),
                t.path().join("assets").display()
            ),
        );
        t.file("home/.claude/settings.json", 20);
        t.file("home/.claude/.credentials.json", 30);
        t.file("home/.claude/skills/pdf/SKILL.md", 40);
        t.file("home/.claude/shell-snapshots/s.sh", 50);
        let session = serde_json::json!({ "cwd": project.display().to_string() }).to_string();
        t.text("home/.claude/projects/enc/1.jsonl", &format!("{session}\n"));
        t.text(
            "home/.claude.json",
            &serde_json::json!({ "projects": { project.display().to_string(): {} } }).to_string(),
        );
        t.file("home/.gitconfig", 15);

        let desk = "home/AppData/Local/Claude-Data/claude_abc";
        t.file(&format!("{desk}/claude_desktop_config.json"), 25);
        t.file(&format!("{desk}/config.json"), 35);
        t.file(&format!("{desk}/vm_bundles/big.img"), 9_000);
        t.file(&format!("{desk}/Local Storage/leveldb/1.log"), 45);
        project
    }

    #[test]
    fn scans_a_complete_environment() {
        let t = TempDir::new("scan-full");
        let project = fake_pc(&t);
        let r = run(&roots(&t, Vec::new()));

        // Claude Code: entries classified with default selection.
        let cc = &group(&r, "claude-code").items;
        let claude_dir = &cc[0];
        let child = |n: &str| claude_dir.children.iter().find(|c| c.label == n).expect(n);
        assert!(child("CLAUDE.md").selected);
        assert!(child("skills").selected);
        assert_eq!(child("skills").size_bytes, 40);
        assert!(!child("shell-snapshots").selected);
        assert!(child(".credentials.json").locked);
        assert!(!child(".credentials.json").selected);
        assert!(cc.iter().any(|i| i.label == ".claude.json" && i.selected));

        // Claude Desktop: config kept, VM images and sign-in data not.
        let desk = &group(&r, "claude-desktop").items[0];
        let dchild = |n: &str| desk.children.iter().find(|c| c.label == n).expect(n);
        assert!(dchild("claude_desktop_config.json").selected);
        assert!(!dchild("vm_bundles").selected);
        assert_eq!(dchild("vm_bundles").size_bytes, 9_000);
        assert!(dchild("Local Storage").locked);

        // Projects: found from history, rebuildable folders skipped.
        let projects = &group(&r, "projects").items;
        assert_eq!(projects.len(), 1);
        let p = &projects[0];
        assert_eq!(PathBuf::from(&p.path), project);
        assert_eq!(p.size_bytes, 110);
        assert_eq!(p.excluded_bytes, 5_700);
        assert!(p.note.contains("1 session"));
        assert!(p.selected);

        // Shared files: the logo mentioned in CLAUDE.md, not the folder.
        let assets = &group(&r, "assets").items;
        assert_eq!(assets.len(), 1);
        assert_eq!(assets[0].label, "logo.png");

        // Git identity.
        assert!(
            group(&r, "system")
                .items
                .iter()
                .any(|i| i.label == ".gitconfig")
        );
    }

    #[test]
    fn user_added_paths_are_listed_and_missing_ones_flagged() {
        let t = TempDir::new("scan-extra");
        fake_pc(&t);
        let extra = t.dir("extra-folder");
        t.file("extra-folder/a.txt", 11);
        let gone = t.path().join("gone");
        let r = run(&roots(
            &t,
            vec![extra.display().to_string(), gone.display().to_string()],
        ));
        let assets = &group(&r, "assets").items;
        let added: Vec<&ScanItem> = assets.iter().filter(|i| i.user_added).collect();
        assert_eq!(added.len(), 2);
        assert_eq!(added[0].size_bytes, 11);
        assert!(added[1].missing && !added[1].selected);
    }

    #[test]
    fn empty_pc_gives_empty_groups_without_errors() {
        let t = TempDir::new("scan-empty");
        t.dir("home");
        let r = run(&roots(&t, Vec::new()));
        assert!(group(&r, "claude-code").items[0].missing);
        assert!(group(&r, "claude-desktop").items.is_empty());
        assert!(group(&r, "projects").items.is_empty());
    }

    #[test]
    fn cancelled_scan_returns_cancelled() {
        let t = TempDir::new("scan-cancel");
        fake_pc(&t);
        let cancel = AtomicBool::new(true);
        let mut emit = |_: &Snapshot<'_>| {};
        assert!(scan(&roots(&t, Vec::new()), &cancel, &mut emit).is_err());
    }

    #[test]
    fn progress_is_reported_for_every_phase() {
        let t = TempDir::new("scan-progress");
        fake_pc(&t);
        let cancel = AtomicBool::new(false);
        let mut steps = Vec::new();
        let mut emit = |s: &Snapshot<'_>| steps.push(s.step);
        scan(&roots(&t, Vec::new()), &cancel, &mut emit).expect("scan");
        for step in 1..=TOTAL_STEPS {
            assert!(steps.contains(&step), "phase {step} reported");
        }
    }

    #[test]
    fn finds_paths_in_text() {
        let text =
            "Logo: `E:\\Software\\Claude\\logo.png`. Folder H:\\Claude and \"D:\\A B\\c.txt\" x:y";
        assert_eq!(
            paths_in_text(text),
            vec![
                "E:\\Software\\Claude\\logo.png".to_string(),
                "H:\\Claude".to_string(),
                "D:\\A".to_string()
            ]
        );
    }
}

#[cfg(test)]
mod real_pc {
    use super::*;

    /// Scans this PC and prints a summary. Run with `cargo test real_pc -- --ignored --nocapture`.
    #[test]
    #[ignore = "reads the real user profile"]
    fn real_pc_scan() {
        let roots = Roots::from_env(Vec::new()).expect("profile folders");
        let cancel = AtomicBool::new(false);
        let mut emit = |_: &Snapshot<'_>| {};
        let r = scan(&roots, &cancel, &mut emit).expect("scan");
        println!("scan took {} ms", r.duration_ms);
        for g in &r.groups {
            let sel: u64 = g
                .items
                .iter()
                .map(|i| {
                    if i.children.is_empty() {
                        if i.selected { i.size_bytes } else { 0 }
                    } else {
                        i.children
                            .iter()
                            .filter(|c| c.selected)
                            .map(|c| c.size_bytes)
                            .sum()
                    }
                })
                .sum();
            println!(
                "== {} ({} items, selected {} MB)",
                g.label,
                g.items.len(),
                sel / 1_048_576
            );
            for i in &g.items {
                println!(
                    "  [{}] {} | {} MB, {} files, excl {} MB | {}",
                    if i.selected { 'x' } else { ' ' },
                    i.path,
                    i.size_bytes / 1_048_576,
                    i.file_count,
                    i.excluded_bytes / 1_048_576,
                    i.note
                );
                for c in &i.children {
                    println!(
                        "      [{}] {} | {} KB | {:?}",
                        if c.selected { 'x' } else { ' ' },
                        c.label,
                        c.size_bytes / 1024,
                        c.advice
                    );
                }
            }
        }
    }
}
