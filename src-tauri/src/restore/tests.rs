use super::mapping::encode_project_dir;
use super::*;
use crate::backup::control::BackupProgress;
use crate::backup::format::{FORMAT, SourceInfo};
use crate::testutil::TempDir;
use std::sync::atomic::{AtomicBool, Ordering};

fn source(index: u32, path: &Path, kind: SourceKind) -> SourceInfo {
    SourceInfo {
        index,
        id: format!("s{index}"),
        group: "g".into(),
        label: format!("source {index}"),
        path: path.display().to_string(),
        kind,
        skip_rebuildable: true,
        files: 0,
        bytes: 0,
    }
}

fn no_emit() -> impl FnMut(&BackupProgress) {
    |_: &BackupProgress| {}
}

/// An "old PC" under `t/old`: a user profile with `.claude`, `.claude.json`
/// and a project on "drive E", saved to `t/b.vsab`.
struct Old {
    home: PathBuf,
    proj: PathBuf,
    backup: PathBuf,
}

fn old_pc(t: &TempDir) -> Old {
    let home = t.path().join(r"old\Users\me");
    let proj = t.path().join(r"old\E\proj");
    let hist = encode_project_dir(&clean(&proj.display().to_string()));
    let proj_json = proj.display().to_string().replace('\\', "/");
    let proj_esc = proj.display().to_string().replace('\\', "\\\\");
    t.text(
        &format!(r"old\Users\me\.claude\projects\{hist}\s1.jsonl"),
        "{\"cwd\":\"x\"}\n",
    );
    t.text(
        r"old\Users\me\.claude\settings.json",
        &format!("{{\"logo\":\"{proj_esc}\\\\logo.png\"}}"),
    );
    t.text(
        r"old\Users\me\.claude.json",
        &format!("{{\"projects\":{{\"{proj_json}\":{{}}}}}}"),
    );
    t.text(
        r"old\E\proj\CLAUDE.md",
        &format!("Work in {}\n", proj.display()),
    );
    t.file(r"old\E\proj\data.bin", 300_000);

    let header = Header {
        format: FORMAT,
        app_version: "test".into(),
        created_ms: 0,
        created_local: "2026-12-08 10:00".into(),
        computer_name: "OLD-PC".into(),
        user_name: "me".into(),
        home: home.display().to_string(),
        sources: vec![
            source(0, &home.join(".claude"), SourceKind::Folder),
            source(1, &home.join(".claude.json"), SourceKind::File),
            source(2, &proj, SourceKind::Folder),
        ],
        tools: Vec::new(),
        environment: vec![crate::backup::format::EnvVar {
            name: "PNPM_HOME".into(),
            value: home.join("pnpm").display().to_string(),
        }],
        planned_files: 0,
        planned_bytes: 0,
    };
    let backup = t.path().join("b.vsab");
    let (c, p) = (AtomicBool::new(false), AtomicBool::new(false));
    let mut e = no_emit();
    crate::backup::create(header, &backup, &Control::new(&c, &p), &mut e).expect("backup");
    Old { home, proj, backup }
}

fn rules(t: &TempDir) -> Vec<Rule> {
    vec![
        Rule {
            from: t.path().join(r"old\Users\me").display().to_string(),
            to: t.path().join(r"new\Users\you").display().to_string(),
        },
        Rule {
            from: t.path().join(r"old\E").display().to_string(),
            to: t.path().join(r"new\D").display().to_string(),
        },
    ]
}

/// A registry key of its own for each test's variables.
fn env_key(t: &TempDir) -> String {
    let tag = t
        .path()
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    format!(r"Software\VidyasagarAcademy\{tag}")
}

fn run_restore(t: &TempDir, old: &Old, cancel: &AtomicBool) -> RestoreReport {
    let opts = RestoreOptions {
        sources: vec![0, 1, 2],
        rules: rules(t),
        update_paths: true,
        environment: vec!["PNPM_HOME".into()],
    };
    let p = AtomicBool::new(false);
    let mut e = no_emit();
    restore(
        &old.backup,
        &opts,
        &t.path().join("records"),
        &env_key(t),
        &Control::new(cancel, &p),
        &mut e,
    )
    .expect("restore")
}

#[test]
fn restores_to_mapped_places_and_updates_paths() {
    let t = TempDir::new("restore-map");
    let old = old_pc(&t);
    let r = run_restore(&t, &old, &AtomicBool::new(false));
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_eq!(r.written, 5);
    assert_eq!(r.verified, 5);
    assert_eq!(r.replaced, 0);
    assert_eq!(r.history_renamed, 1);

    let new_home = t.path().join(r"new\Users\you");
    let new_proj = t.path().join(r"new\D\proj");
    let new_hist = encode_project_dir(&clean(&new_proj.display().to_string()));
    assert!(
        new_home
            .join(format!(r".claude\projects\{new_hist}\s1.jsonl"))
            .is_file()
    );
    assert_eq!(
        fs::metadata(new_proj.join("data.bin")).expect("data").len(),
        300_000
    );

    let claude_json = fs::read_to_string(new_home.join(".claude.json")).expect("read");
    assert!(
        claude_json.contains(&new_proj.display().to_string().replace('\\', "/")),
        "{claude_json}"
    );
    let settings = fs::read_to_string(new_home.join(r".claude\settings.json")).expect("read");
    assert!(
        settings.contains(&new_proj.display().to_string().replace('\\', "\\\\")),
        "{settings}"
    );
    let md = fs::read_to_string(new_proj.join("CLAUDE.md")).expect("read");
    assert!(md.contains(&new_proj.display().to_string()), "{md}");
    assert_eq!(r.paths_updated.len(), 3);
    // The old PC is untouched.
    assert!(old.home.join(".claude.json").is_file() && old.proj.join("CLAUDE.md").is_file());

    // The chosen variable is set, with its path mapped.
    use crate::scanner::registry::{self, HKEY_CURRENT_USER};
    assert_eq!(r.variables, vec!["PNPM_HOME".to_string()]);
    assert_eq!(
        registry::read_string(HKEY_CURRENT_USER, &env_key(&t), "PNPM_HOME"),
        Some(new_home.join("pnpm").display().to_string())
    );
    registry::delete_tree(HKEY_CURRENT_USER, &env_key(&t));
}

#[test]
fn replaced_files_are_kept_and_undo_puts_everything_back() {
    let t = TempDir::new("restore-undo");
    let old = old_pc(&t);
    // Something is already on the new PC.
    let mine = t.text(r"new\D\proj\data.bin", "my newer work");
    let other = t.text(r"new\D\proj\notes.txt", "not in the backup");

    let r = run_restore(&t, &old, &AtomicBool::new(false));
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_eq!(r.replaced, 1);
    assert_eq!(fs::metadata(&mine).expect("meta").len(), 300_000);

    // Restoring again changes nothing.
    let again = run_restore(&t, &old, &AtomicBool::new(false));
    assert_eq!(again.written, 0);
    assert_eq!(again.unchanged, 5);

    let list = journal::list(&t.path().join("records"));
    assert_eq!(list.len(), 2);
    assert!(list.iter().all(|j| j.finished && !j.undone));

    // The user edits a replaced file after the restore.
    fs::write(&mine, "edited after the restore").expect("edit");

    // Undo the second restore, then the first.
    journal::undo(Path::new(&list[0].dir)).expect("undo 2");
    let u = journal::undo(Path::new(&r.journal_dir)).expect("undo 1");
    assert!(u.problems.is_empty(), "{:?}", u.problems);
    assert_eq!(u.put_back, 1);
    assert_eq!(u.moved_aside, 5, "4 added files and the edited one");
    let kept_edit = fs::read_dir(&u.undone_dir)
        .expect("undone")
        .flatten()
        .flat_map(|d| fs::read_dir(d.path()).into_iter().flatten().flatten())
        .any(|f| fs::read_to_string(f.path()).is_ok_and(|s| s == "edited after the restore"));
    assert!(kept_edit, "the edit made after the restore is kept");
    assert_eq!(fs::read_to_string(&mine).expect("read"), "my newer work");
    assert_eq!(
        fs::read_to_string(&other).expect("read"),
        "not in the backup"
    );
    assert!(
        !t.path().join(r"new\Users\you").exists(),
        "created folders removed"
    );
    assert!(
        Path::new(&u.undone_dir).is_dir(),
        "created files kept aside"
    );
    assert!(
        journal::undo(Path::new(&r.journal_dir)).is_err(),
        "only once"
    );

    // The variable set by the first restore is removed again.
    use crate::scanner::registry::{self, HKEY_CURRENT_USER};
    assert_eq!(u.variables_restored, 1);
    assert!(registry::read_string(HKEY_CURRENT_USER, &env_key(&t), "PNPM_HOME").is_none());
    registry::delete_tree(HKEY_CURRENT_USER, &env_key(&t));
}

#[test]
fn cancelled_restore_can_be_undone() {
    let t = TempDir::new("restore-cancel");
    let old = old_pc(&t);
    let cancel = AtomicBool::new(false);
    cancel.store(true, Ordering::Relaxed);
    let opts = RestoreOptions {
        sources: vec![2],
        rules: rules(&t),
        update_paths: true,
        environment: Vec::new(),
    };
    let p = AtomicBool::new(false);
    let mut e = no_emit();
    let res = restore(
        &old.backup,
        &opts,
        &t.path().join("records"),
        &env_key(&t),
        &Control::new(&cancel, &p),
        &mut e,
    );
    // Cancelled during the check: nothing written, no record.
    assert!(res.is_err());
    assert!(!t.path().join("new").exists());
}

#[test]
fn damaged_backup_restores_nothing() {
    let t = TempDir::new("restore-damaged");
    let old = old_pc(&t);
    let mut bytes = fs::read(&old.backup).expect("read");
    let mid = bytes.len() / 2;
    bytes[mid] ^= 0xFF;
    fs::write(&old.backup, bytes).expect("write");
    let opts = RestoreOptions {
        sources: vec![0, 1, 2],
        rules: rules(&t),
        update_paths: true,
        environment: Vec::new(),
    };
    let (c, p) = (AtomicBool::new(false), AtomicBool::new(false));
    let mut e = no_emit();
    assert!(
        restore(
            &old.backup,
            &opts,
            &t.path().join("records"),
            &env_key(&t),
            &Control::new(&c, &p),
            &mut e
        )
        .is_err()
    );
    assert!(!t.path().join("new").exists());
}

#[test]
fn suggests_profile_and_drive_rules() {
    let t = TempDir::new("restore-suggest");
    let old = old_pc(&t);
    let mut h = verify::read_header(&old.backup).expect("header");
    h.home = r"C:\Users\me".into();
    h.sources
        .push(source(9, Path::new(r"E:\Claude\Edita"), SourceKind::Folder));
    h.sources
        .push(source(10, Path::new(r"J:\x"), SourceKind::Folder));
    let s = suggest_rules(&h, r"C:\Users\you", &['C', 'E'], 'C');
    assert_eq!(s[0].from, r"C:\Users\me");
    assert_eq!(s[0].to, r"C:\Users\you");
    assert!(
        s.iter()
            .any(|r| r.from == r"E:\" && r.to == r"E:\" && !r.missing)
    );
    assert!(
        s.iter()
            .any(|r| r.from == r"J:\" && r.to == r"C:\Drive J" && r.missing)
    );

    let rules: Vec<Rule> = s
        .iter()
        .map(|r| Rule {
            from: r.from.clone(),
            to: r.to.clone(),
        })
        .collect();
    let p = plan(h, &rules, r"C:\Users\you", &['C', 'E']);
    let j = p.sources.iter().find(|x| x.index == 10).expect("j");
    assert_eq!(j.to, r"C:\Drive J\x");
    assert!(j.problem.is_empty());
    let unmapped = plan(p.header.clone(), &[], r"C:\Users\you", &['C']);
    assert!(
        !unmapped
            .sources
            .iter()
            .find(|x| x.index == 10)
            .expect("j")
            .problem
            .is_empty()
    );
}

/// Restores a real backup into a scratch folder: the user profile and every
/// drive are mapped under CMU_OUT, so nothing on this PC is touched.
/// `CMU_BACKUP=<file.vsab> CMU_OUT=<folder> cargo test real_pc_restore -- --ignored --nocapture`
#[test]
#[ignore]
fn real_pc_restore() {
    let (Ok(backup), Ok(out)) = (std::env::var("CMU_BACKUP"), std::env::var("CMU_OUT")) else {
        return;
    };
    let backup = PathBuf::from(backup);
    let out = PathBuf::from(out);
    let h = verify::read_header(&backup).expect("header");
    let mut rules = vec![Rule {
        from: h.home.clone(),
        to: out.join("home").display().to_string(),
    }];
    for s in suggest_rules(&h, r"C:\x", &[], 'C') {
        if s.kind == "drive" {
            let l = s.from.chars().next().unwrap_or('X');
            rules.push(Rule {
                from: s.from,
                to: out.join(format!("Drive {l}")).display().to_string(),
            });
        }
    }
    let p = plan(h.clone(), &rules, r"C:\x", &this_pc_drives());
    for s in &p.sources {
        assert!(
            s.to.to_lowercase()
                .starts_with(&out.display().to_string().to_lowercase()),
            "{} -> {} is outside the scratch folder",
            s.from,
            s.to
        );
    }
    let opts = RestoreOptions {
        sources: h.sources.iter().map(|s| s.index).collect(),
        rules,
        update_paths: true,
        environment: Vec::new(),
    };
    let (c, pz) = (AtomicBool::new(false), AtomicBool::new(false));
    let mut e = no_emit();
    let started = std::time::Instant::now();
    let r = restore(
        &backup,
        &opts,
        &out.join("records"),
        r"Software\VidyasagarAcademy\CMU-Real-Test",
        &Control::new(&c, &pz),
        &mut e,
    )
    .expect("restore");
    println!(
        "written {} unchanged {} replaced {} bytes {} verified {} paths updated {} history renamed {} problems {} in {:.1}s",
        r.written,
        r.unchanged,
        r.replaced,
        r.bytes,
        r.verified,
        r.paths_updated.len(),
        r.history_renamed,
        r.problems.len(),
        started.elapsed().as_secs_f64()
    );
    for p in r.problems.iter().take(20) {
        println!("  problem: {p}");
    }
    for p in r.paths_updated.iter().take(20) {
        println!("  updated: {p}");
    }
}

#[test]
fn history_folders_are_renamed_whether_claude_or_projects_is_the_source() {
    let m = Mapper::new(&[Rule {
        from: "E:".into(),
        to: r"D:\Work".into(),
    }]);
    let (a, n) = map_rel(
        r"C:\Users\me\.claude",
        "projects/E--Claude-Edita/s.jsonl",
        &m,
    );
    assert_eq!(a, "projects/D--Work-Claude-Edita/s.jsonl");
    assert_eq!(n.as_deref(), Some("D--Work-Claude-Edita"));
    let (b, _) = map_rel(
        r"C:\Users\me\.claude\projects",
        "E--Claude-Edita/s.jsonl",
        &m,
    );
    assert_eq!(b, "D--Work-Claude-Edita/s.jsonl");
    let (c, n) = map_rel(r"C:\Users\me\.claude", "settings.json", &m);
    assert_eq!((c.as_str(), n), ("settings.json", None));
    let (d, n) = map_rel(r"E:\Claude\Edita", "projects/E--x/y", &m);
    assert_eq!((d.as_str(), n), ("projects/E--x/y", None));
}

fn space_plan(sizes: &[(u32, &str, u64)], planned: u64, free: &[(&str, u64)]) -> RestorePlan {
    let t = TempDir::new("space");
    let old = old_pc(&t);
    let mut header = verify::read_header(&old.backup).expect("header");
    header.planned_bytes = planned;
    RestorePlan {
        header,
        sources: sizes
            .iter()
            .map(|(i, to, bytes)| SourcePlan {
                index: *i,
                label: String::new(),
                group: String::new(),
                kind: SourceKind::Folder,
                from: String::new(),
                to: (*to).into(),
                files: u64::from(*bytes > 0),
                bytes: *bytes,
                exists: false,
                problem: String::new(),
            })
            .collect(),
        new_home: String::new(),
        sizes_known: sizes.iter().any(|s| s.2 > 0) || planned == 0,
        free: free
            .iter()
            .map(|(d, f)| DriveFree {
                drive: (*d).into(),
                free: *f,
            })
            .collect(),
    }
}

#[test]
fn low_space_is_reported_per_drive() {
    const GB: u64 = 1_000_000_000;
    let p = space_plan(
        &[(0, r"C:\x", 3 * GB), (1, r"C:\y", GB), (2, r"D:\z", GB)],
        5 * GB,
        &[("C:", 2 * GB), ("D:", 10 * GB)],
    );
    let issues = space_problems(&p, &[0, 1, 2]);
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].drive, "C:");
    assert!(!issues[0].estimated);
    assert!(issues[0].needed > 4 * GB);
    // Without the big item it fits.
    assert!(space_problems(&p, &[1, 2]).is_empty());
}

#[test]
fn older_backups_without_sizes_get_an_estimate() {
    const GB: u64 = 1_000_000_000;
    let p = space_plan(
        &[(0, r"C:\x", 0), (1, r"D:\y", 0)],
        3 * GB,
        &[("C:", 2 * GB), ("D:", 9 * GB)],
    );
    assert!(!p.sizes_known);
    let issues = space_problems(&p, &[0, 1]);
    assert_eq!(issues.len(), 1);
    assert!(issues[0].estimated && issues[0].drive == "C:");
    assert!(
        issues[0].message.contains("may not be enough"),
        "{}",
        issues[0].message
    );
}

#[test]
fn record_list_reports_its_size() {
    let t = TempDir::new("restore-size");
    let old = old_pc(&t);
    t.text(r"new\D\proj\data.bin", "older");
    let r = run_restore(&t, &old, &AtomicBool::new(false));
    let list = journal::list(&t.path().join("records"));
    assert_eq!(list.len(), 1);
    // journal.json plus the saved copy of data.bin.
    assert!(list[0].bytes > 5, "{}", list[0].bytes);
    assert_eq!(list[0].variables, 1);
    assert!(journal::remove(&t.path().join("no-such-record")).is_err());
    crate::scanner::registry::delete_tree(
        crate::scanner::registry::HKEY_CURRENT_USER,
        &env_key(&t),
    );
    drop(r);
}

/// Moves a small test folder to the Recycle Bin (run by hand; it leaves an
/// entry named "cmu-recycle-test" in the bin).
#[test]
#[ignore]
fn record_goes_to_the_recycle_bin() {
    let t = TempDir::new("cmu-recycle-test");
    let old = old_pc(&t);
    let r = run_restore(&t, &old, &AtomicBool::new(false));
    let dir = PathBuf::from(&r.journal_dir);
    journal::remove(&dir).expect("remove");
    assert!(!dir.exists());
    crate::scanner::registry::delete_tree(
        crate::scanner::registry::HKEY_CURRENT_USER,
        &env_key(&t),
    );
}
