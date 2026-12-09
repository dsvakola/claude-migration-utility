use super::control::BackupProgress;
use super::format::{SourceInfo, SourceKind};
use super::*;
use crate::testutil::TempDir;
use std::sync::atomic::{AtomicBool, Ordering};

fn header(sources: Vec<SourceInfo>) -> Header {
    Header {
        format: FORMAT,
        app_version: "test".into(),
        created_ms: 1_700_000_000_000,
        created_local: "2026-12-08 10:00".into(),
        computer_name: "OLD-PC".into(),
        user_name: "me".into(),
        home: r"C:\Users\me".into(),
        sources,
        tools: Vec::new(),
        environment: Vec::new(),
        planned_files: 0,
        planned_bytes: 0,
    }
}

fn source(index: u32, path: &Path, kind: SourceKind) -> SourceInfo {
    SourceInfo {
        index,
        id: format!("s{index}"),
        group: "projects".into(),
        label: "x".into(),
        path: path.display().to_string(),
        kind,
        skip_rebuildable: true,
        files: 0,
        bytes: 0,
    }
}

fn run(h: Header, dest: &Path, cancel: &AtomicBool) -> Result<BackupReport, AppError> {
    let pause = AtomicBool::new(false);
    let ctl = Control::new(cancel, &pause);
    let mut emit = |_: &BackupProgress| {};
    create(h, dest, &ctl, &mut emit)
}

fn verify_file(path: &Path) -> VerifyReport {
    let (c, p) = (AtomicBool::new(false), AtomicBool::new(false));
    let ctl = Control::new(&c, &p);
    let mut emit = |_: &BackupProgress| {};
    let mut t = Tracker::new(&mut emit, Phase::Verifying, 0, 0);
    verify::verify(path, &ctl, &mut t).expect("verify")
}

/// Builds a small project with text, binary, empty, nested, long and
/// non-English file names.
fn sample(t: &TempDir) -> PathBuf {
    t.text("proj/CLAUDE.md", "# Rules\nAddress me as Professor.\n");
    t.file("proj/src/big.bin", 3 * 1024 * 1024 + 17);
    t.file("proj/empty.txt", 0);
    t.text("proj/मराठी नाव/फाइल.txt", "नमस्कार");
    let long = "a-very-long-folder-name-that-goes-on-and-on-".repeat(3);
    t.text(&format!("proj/{long}/{long}.json"), "{}");
    t.file("proj/node_modules/pkg/index.js", 500);
    t.path().join("proj")
}

#[test]
fn backup_writes_every_file_and_verifies() {
    let t = TempDir::new("backup-ok");
    let proj = sample(&t);
    let logo = t.file("logo.png", 1234);
    let out = t.dir("out").join("test.vsab");
    let h = header(vec![
        source(0, &proj, SourceKind::Folder),
        source(1, &logo, SourceKind::File),
    ]);
    let r = run(h, &out, &AtomicBool::new(false)).expect("backup");

    assert_eq!(r.files, 6, "node_modules is skipped");
    assert_eq!(r.bytes, 3 * 1024 * 1024 + 17 + 1234 + 33 + 21 + 2);
    assert!(r.skipped.is_empty() && r.incomplete.is_empty());
    assert!(r.archive_bytes > 0 && r.archive_bytes < r.bytes);
    assert!(!out.with_extension("vsab.partial").exists());
    let v = r.verify.expect("verified");
    assert!(v.ok, "{:?}", v.problems);
    assert_eq!(v.files, 6);

    let h = verify::read_header(&out).expect("header");
    assert_eq!(h.computer_name, "OLD-PC");
    assert_eq!(h.planned_files, 6);
    assert_eq!(h.sources.len(), 2);
}

#[test]
fn damaged_file_is_reported() {
    let t = TempDir::new("backup-damage");
    let proj = sample(&t);
    let out = t.dir("out").join("test.vsab");
    run(
        header(vec![source(0, &proj, SourceKind::Folder)]),
        &out,
        &AtomicBool::new(false),
    )
    .expect("backup");

    // Flip one byte in the middle of the file.
    let mut bytes = std::fs::read(&out).expect("read");
    let mid = bytes.len() / 2;
    bytes[mid] ^= 0xFF;
    std::fs::write(&out, &bytes).expect("write");
    let v = verify_file(&out);
    assert!(!v.ok);
    assert!(!v.problems.is_empty());

    // A cut-off file (copy stopped half way) is reported too.
    std::fs::write(&out, &bytes[..mid]).expect("write");
    let v = verify_file(&out);
    assert!(!v.ok);
}

#[test]
fn existing_file_is_kept_not_overwritten() {
    let t = TempDir::new("backup-keep");
    let proj = sample(&t);
    let out = t.dir("out").join("test.vsab");
    std::fs::write(&out, b"older backup").expect("write");
    let r = run(
        header(vec![source(0, &proj, SourceKind::Folder)]),
        &out,
        &AtomicBool::new(false),
    )
    .expect("backup");
    let kept = PathBuf::from(r.replaced_as.expect("kept"));
    assert_eq!(std::fs::read(&kept).expect("read"), b"older backup");
    assert!(verify_file(&out).ok);
}

#[test]
fn cancel_leaves_no_file() {
    let t = TempDir::new("backup-cancel");
    let proj = sample(&t);
    let out = t.dir("out").join("test.vsab");
    let cancel = AtomicBool::new(true);
    let e = run(
        header(vec![source(0, &proj, SourceKind::Folder)]),
        &out,
        &cancel,
    )
    .expect_err("cancelled");
    assert!(e.to_string().contains("cancelled"));
    assert!(!out.exists());
    assert!(!partial_path(&out).exists());
    cancel.store(false, Ordering::SeqCst);
}

#[test]
fn backup_file_inside_a_source_is_not_backed_up() {
    let t = TempDir::new("backup-self");
    let proj = sample(&t);
    let out = proj.join("self.vsab");
    let r = run(
        header(vec![source(0, &proj, SourceKind::Folder)]),
        &out,
        &AtomicBool::new(false),
    )
    .expect("backup");
    assert_eq!(r.files, 5);
    assert!(r.verify.expect("verified").ok);
}

#[test]
fn not_a_backup_is_refused() {
    let t = TempDir::new("backup-bad");
    let f = t.text("x.vsab", "hello");
    assert!(verify::read_header(&f).is_err());
    assert!(!verify_file(&f).ok);
}

/// Backs up this PC's default selection into the folder in `CMU_OUT` and
/// prints the timings. Run with
/// `cargo test --release real_pc_backup -- --ignored --nocapture`.
#[test]
#[ignore = "reads the real user profile and writes a large file"]
fn real_pc_backup() {
    use crate::scanner::{Roots, scan, walk::Snapshot};
    let out_dir = PathBuf::from(std::env::var("CMU_OUT").expect("set CMU_OUT"));
    let roots = Roots::from_env(Vec::new()).expect("profile folders");
    let cancel = AtomicBool::new(false);
    let mut emit = |_: &Snapshot<'_>| {};
    let report = scan(&roots, &cancel, &mut emit).expect("scan");
    fn ids(items: &[crate::scanner::ScanItem], out: &mut Vec<String>) {
        for i in items {
            if i.children.is_empty() {
                if i.selected {
                    out.push(i.id.clone());
                }
            } else {
                ids(&i.children, out);
            }
        }
    }
    let mut chosen = Vec::new();
    for g in &report.groups {
        ids(&g.items, &mut chosen);
    }
    let env = crate::scanner::registry::string_values(
        crate::scanner::registry::HKEY_CURRENT_USER,
        "Environment",
    );
    let sel = select::select(&report, &chosen, &env);
    let mut h = header(sel.sources);
    h.tools = sel.tools;
    let dest = out_dir.join("real.vsab");
    let started = std::time::Instant::now();
    let mut last = std::time::Instant::now();
    let pause = AtomicBool::new(false);
    let ctl = Control::new(&cancel, &pause);
    let mut writing_ms = 0u128;
    let mut emit = |p: &BackupProgress| {
        if p.phase == Phase::Verifying && writing_ms == 0 {
            writing_ms = started.elapsed().as_millis();
        }
        if last.elapsed().as_secs() >= 10 {
            println!(
                "{:?} {} / {} files, {} MB, {}",
                p.phase,
                p.files_done,
                p.files_total,
                p.bytes_done >> 20,
                p.current
            );
            last = std::time::Instant::now();
        }
    };
    let r = create(h, &dest, &ctl, &mut emit).expect("backup");
    let v = r.verify.as_ref().expect("verified");
    println!(
        "files {} | {} MB -> {} MB | total {} ms | verify ok {} ({} problems) | skipped {} | incomplete {}",
        r.files,
        r.bytes >> 20,
        r.archive_bytes >> 20,
        r.duration_ms,
        v.ok,
        v.problems.len(),
        r.skipped_count,
        r.incomplete.len()
    );
    for s in r.skipped.iter().take(10) {
        println!("  skipped {} : {}", s.path, s.reason);
    }
    for s in r.incomplete.iter().take(10) {
        println!("  incomplete {s}");
    }
    println!("writing phase ended at {writing_ms} ms");
    let _ = std::fs::remove_file(&dest);
}
