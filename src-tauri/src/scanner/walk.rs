//! Folder measuring with exclusions, progress reporting and cancellation.
//! Symbolic links and junctions are never followed.

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Returned when the user cancels the scan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cancelled;

const EMIT_EVERY: Duration = Duration::from_millis(100);
const MAX_EXCLUDED_NAMES: usize = 8;

/// What the UI is told while scanning.
#[derive(Debug, Clone, Copy)]
pub struct Snapshot<'s> {
    pub step: u32,
    pub total_steps: u32,
    pub phase: &'s str,
    pub path: &'s Path,
    pub files: u64,
    pub bytes: u64,
}

pub type Emit<'a> = &'a mut dyn FnMut(&Snapshot<'_>);

/// Shared progress state for one scan.
pub struct Progress<'a> {
    cancel: &'a AtomicBool,
    emit: Emit<'a>,
    step: u32,
    total_steps: u32,
    phase: String,
    files: u64,
    bytes: u64,
    last: Instant,
}

impl<'a> Progress<'a> {
    pub fn new(cancel: &'a AtomicBool, emit: Emit<'a>) -> Self {
        Self {
            cancel,
            emit,
            step: 0,
            total_steps: 0,
            phase: String::new(),
            files: 0,
            bytes: 0,
            last: Instant::now(),
        }
    }

    pub fn check(&self) -> Result<(), Cancelled> {
        if self.cancel.load(Ordering::Relaxed) {
            Err(Cancelled)
        } else {
            Ok(())
        }
    }

    /// Starts a new scan phase and reports it at once.
    pub fn phase(
        &mut self,
        step: u32,
        total_steps: u32,
        label: &str,
        at: &Path,
    ) -> Result<(), Cancelled> {
        self.check()?;
        self.step = step;
        self.total_steps = total_steps;
        self.phase = label.to_string();
        self.report(at);
        Ok(())
    }

    /// Marks a visited folder during a search: checks for cancel and reports
    /// the location now and then.
    pub fn visit(&mut self, at: &Path) -> Result<(), Cancelled> {
        self.check()?;
        if self.last.elapsed() >= EMIT_EVERY {
            self.report(at);
        }
        Ok(())
    }

    fn report(&mut self, at: &Path) {
        (self.emit)(&Snapshot {
            step: self.step,
            total_steps: self.total_steps,
            phase: &self.phase,
            path: at,
            files: self.files,
            bytes: self.bytes,
        });
        self.last = Instant::now();
    }

    fn add(&mut self, at: &Path, files: u64, bytes: u64) {
        self.files += files;
        self.bytes += bytes;
        if self.last.elapsed() >= EMIT_EVERY {
            self.report(at);
        }
    }
}

/// Size of a file or folder, split into what will be backed up and what is
/// excluded as rebuildable (for example `node_modules`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Measure {
    pub bytes: u64,
    pub files: u64,
    pub excluded_bytes: u64,
    pub excluded_files: u64,
    /// Names of the excluded folders (first few, for display).
    pub excluded_names: Vec<String>,
    /// Folders that could not be read (permissions, in use).
    pub unreadable: u64,
}

/// Measures `path`. `exclude(parent, name)` is asked for each sub-folder;
/// when it returns true the folder is counted as excluded.
pub fn measure(
    path: &Path,
    exclude: &dyn Fn(&Path, &str) -> bool,
    p: &mut Progress<'_>,
) -> Result<Measure, Cancelled> {
    p.check()?;
    let mut m = Measure::default();
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(_) => {
            m.unreadable = 1;
            return Ok(m);
        }
    };
    if meta.file_type().is_symlink() {
        return Ok(m);
    }
    if meta.is_file() {
        m.bytes = meta.len();
        m.files = 1;
        p.add(path, 1, meta.len());
        return Ok(m);
    }

    let mut stack: Vec<(std::path::PathBuf, bool)> = vec![(path.to_path_buf(), false)];
    while let Some((dir, excluded)) = stack.pop() {
        p.check()?;
        let entries = match fs::read_dir(&dir) {
            Ok(e) => e,
            Err(_) => {
                m.unreadable += 1;
                continue;
            }
        };
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else {
                m.unreadable += 1;
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let ex = excluded || exclude(&dir, &name);
                if ex
                    && !excluded
                    && m.excluded_names.len() < MAX_EXCLUDED_NAMES
                    && !m.excluded_names.contains(&name)
                {
                    m.excluded_names.push(name);
                }
                stack.push((entry.path(), ex));
            } else {
                let len = entry.metadata().map(|md| md.len()).unwrap_or(0);
                if excluded {
                    m.excluded_bytes += len;
                    m.excluded_files += 1;
                } else {
                    m.bytes += len;
                    m.files += 1;
                }
                p.add(&dir, 1, len);
            }
        }
    }
    Ok(m)
}

/// Exclusion rule that excludes nothing.
pub fn no_exclusions(_: &Path, _: &str) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    fn run(path: &Path, exclude: &dyn Fn(&Path, &str) -> bool) -> Measure {
        let cancel = AtomicBool::new(false);
        let mut emit = |_: &Snapshot<'_>| {};
        let mut p = Progress::new(&cancel, &mut emit);
        measure(path, exclude, &mut p).expect("not cancelled")
    }

    #[test]
    fn counts_files_and_bytes_recursively() {
        let t = TempDir::new("walk-count");
        t.file("a.txt", 10);
        t.file("sub/b.txt", 20);
        t.file("sub/deeper/c.txt", 30);
        let m = run(t.path(), &no_exclusions);
        assert_eq!((m.files, m.bytes), (3, 60));
        assert_eq!(m.excluded_files, 0);
    }

    #[test]
    fn single_file_is_measured() {
        let t = TempDir::new("walk-file");
        let f = t.file("logo.png", 123);
        let m = run(&f, &no_exclusions);
        assert_eq!((m.files, m.bytes), (1, 123));
    }

    #[test]
    fn excluded_folders_are_counted_separately() {
        let t = TempDir::new("walk-exclude");
        t.file("src/main.ts", 5);
        t.file("node_modules/pkg/index.js", 100);
        t.file("node_modules/pkg/deep/x.js", 50);
        let m = run(t.path(), &|_, n| n == "node_modules");
        assert_eq!((m.files, m.bytes), (1, 5));
        assert_eq!((m.excluded_files, m.excluded_bytes), (2, 150));
        assert_eq!(m.excluded_names, vec!["node_modules".to_string()]);
    }

    #[test]
    fn missing_path_is_unreadable_not_an_error() {
        let t = TempDir::new("walk-missing");
        let m = run(&t.path().join("nope"), &no_exclusions);
        assert_eq!(m.unreadable, 1);
        assert_eq!(m.files, 0);
    }

    #[test]
    fn cancel_stops_the_walk() {
        let t = TempDir::new("walk-cancel");
        t.file("a.txt", 1);
        let cancel = AtomicBool::new(true);
        let mut emit = |_: &Snapshot<'_>| {};
        let mut p = Progress::new(&cancel, &mut emit);
        assert_eq!(measure(t.path(), &no_exclusions, &mut p), Err(Cancelled));
    }
}
