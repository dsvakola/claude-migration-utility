//! Backup engine: writes the selected files into one `.vsab` file with a
//! manifest of BLAKE3 hashes, then reads it back to verify it.

pub mod control;
pub mod format;
pub mod plan;
pub mod select;
pub mod verify;
pub mod win;

use std::fs::{self, File};
use std::io::{self, BufWriter, Read};
use std::path::{Path, PathBuf};
use std::time::{Instant, UNIX_EPOCH};

use serde::Serialize;

use crate::error::AppError;
use control::{Control, Emit, Phase, Tracker};
use format::{
    FORMAT, FileEntry, HEADER_NAME, Header, MANIFEST_NAME, Manifest, Skipped, entry_name,
};
use verify::VerifyReport;

/// Most skipped and incomplete files listed in the report (all are in the manifest).
const MAX_LISTED: usize = 200;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupReport {
    pub path: String,
    /// Earlier file with the same name, kept under a new name.
    pub replaced_as: Option<String>,
    pub files: u64,
    pub bytes: u64,
    pub archive_bytes: u64,
    pub skipped: Vec<Skipped>,
    pub skipped_count: u64,
    pub incomplete: Vec<String>,
    pub duration_ms: u64,
    /// `None` when verification was cancelled.
    pub verify: Option<VerifyReport>,
}

/// Gives exactly `remaining` bytes of a file, hashing them on the way. If
/// the file ends early or a read fails, the rest is filled with zeros and
/// the file is marked incomplete, so the archive stays valid.
struct Snapshot<'a, 'b, 'c> {
    file: Option<File>,
    remaining: u64,
    hasher: blake3::Hasher,
    incomplete: bool,
    ctl: &'a Control<'b>,
    t: &'a mut Tracker<'c>,
}

impl Read for Snapshot<'_, '_, '_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.remaining == 0 || buf.is_empty() {
            return Ok(0);
        }
        self.ctl.wait()?;
        let want = buf
            .len()
            .min(usize::try_from(self.remaining).unwrap_or(usize::MAX));
        let got = loop {
            match self.file.as_mut().map(|f| f.read(&mut buf[..want])) {
                Some(Err(e)) if e.kind() == io::ErrorKind::Interrupted => continue,
                other => break other,
            }
        };
        let n = match got {
            Some(Ok(n)) if n > 0 => n,
            _ => {
                self.file = None;
                self.incomplete = true;
                buf[..want].fill(0);
                want
            }
        };
        self.hasher.update(&buf[..n]);
        self.remaining -= n as u64;
        self.t.bytes(n as u64);
        Ok(n)
    }
}

fn millis(t: std::time::SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn partial_path(dest: &Path) -> PathBuf {
    let mut s = dest.as_os_str().to_os_string();
    s.push(".partial");
    PathBuf::from(s)
}

/// New name for an existing file that the backup replaces, so it is kept.
fn replaced_path(dest: &Path, stamp: &str) -> PathBuf {
    let stem = dest
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "backup".into());
    let dir = dest.parent().unwrap_or(Path::new("."));
    let mut n = 1;
    loop {
        let suffix = if n == 1 {
            String::new()
        } else {
            format!(" {n}")
        };
        let p = dir.join(format!(
            "{stem} (replaced {stamp}{suffix}).{}",
            format::EXTENSION
        ));
        if !p.exists() {
            return p;
        }
        n += 1;
    }
}

/// Writes the archive to `partial`. On error the caller deletes it.
fn write_archive(
    partial: &Path,
    header: &Header,
    plan: &plan::Plan,
    ctl: &Control<'_>,
    t: &mut Tracker<'_>,
) -> io::Result<(Manifest, Vec<String>)> {
    let file = File::create(partial)?;
    let enc = lz4_flex::frame::FrameEncoder::new(BufWriter::with_capacity(1 << 20, file));
    let mut tar = tar::Builder::new(enc);

    let append_json = |tar: &mut tar::Builder<_>, name: &str, bytes: Vec<u8>| -> io::Result<()> {
        let mut h = tar::Header::new_gnu();
        h.set_size(bytes.len() as u64);
        h.set_mode(0o644);
        h.set_mtime(header.created_ms / 1000);
        h.set_entry_type(tar::EntryType::Regular);
        tar.append_data(&mut h, name, bytes.as_slice())
    };
    append_json(&mut tar, HEADER_NAME, serde_json::to_vec_pretty(header)?)?;

    let mut manifest = Manifest {
        format: FORMAT,
        files: Vec::with_capacity(plan.files.len()),
        skipped: plan.skipped.clone(),
        total_bytes: 0,
    };
    let mut incomplete = Vec::new();
    for f in &plan.files {
        ctl.wait()?;
        t.current(&f.abs.display().to_string());
        let opened = File::open(&f.abs).and_then(|file| file.metadata().map(|m| (file, m)));
        let (file, meta) = match opened {
            Ok(x) => x,
            Err(e) => {
                manifest.skipped.push(Skipped {
                    path: f.abs.display().to_string(),
                    reason: format!("could not be opened ({e})"),
                });
                t.bytes(f.size);
                t.file_done();
                continue;
            }
        };
        let size = meta.len();
        let modified_ms = meta.modified().map(millis).unwrap_or(0);
        let mut h = tar::Header::new_gnu();
        h.set_size(size);
        h.set_mode(0o644);
        h.set_mtime(modified_ms / 1000);
        h.set_entry_type(tar::EntryType::Regular);
        let mut snap = Snapshot {
            file: Some(file),
            remaining: size,
            hasher: blake3::Hasher::new(),
            incomplete: false,
            ctl,
            t,
        };
        tar.append_data(&mut h, entry_name(f.source, &f.rel), &mut snap)?;
        let (hash, was_incomplete) = (snap.hasher.finalize(), snap.incomplete);
        if was_incomplete {
            incomplete.push(f.abs.display().to_string());
        }
        // Planned size may differ from the size found now.
        t.state.bytes_done = (t.state.bytes_done + f.size).saturating_sub(size);
        t.file_done();
        manifest.total_bytes += size;
        manifest.files.push(FileEntry {
            source: f.source,
            path: f.rel.clone(),
            size,
            modified_ms,
            blake3: hash.to_hex().to_string(),
            incomplete: was_incomplete,
        });
    }
    append_json(&mut tar, MANIFEST_NAME, serde_json::to_vec(&manifest)?)?;
    let enc = tar.into_inner()?;
    let buf = enc.finish().map_err(io::Error::other)?;
    let file = buf.into_inner().map_err(|e| e.into_error())?;
    file.sync_all()?;
    Ok((manifest, incomplete))
}

/// Creates a backup at `dest` from the sources in `header`.
pub fn create(
    mut header: Header,
    dest: &Path,
    ctl: &Control<'_>,
    emit: Emit<'_>,
) -> Result<BackupReport, AppError> {
    let started = Instant::now();
    let cancelled = || AppError::Message("The backup was cancelled. No file was saved.".into());
    let dir = dest.parent().filter(|d| d.is_dir()).ok_or_else(|| {
        AppError::Message(format!(
            "The folder for \"{}\" does not exist.",
            dest.display()
        ))
    })?;
    let partial = partial_path(dest);

    let mut t = Tracker::new(emit, Phase::Preparing, 0, 0);
    t.send();
    let plan = plan::plan(
        &header.sources,
        &[partial.clone(), dest.to_path_buf()],
        ctl,
        &mut t,
    )
    .map_err(|_| cancelled())?;
    header.planned_files = plan.files.len() as u64;
    header.planned_bytes = plan.bytes;
    for src in header.sources.iter_mut() {
        let mine = plan.files.iter().filter(|f| f.source == src.index);
        let (files, bytes) = mine.fold((0, 0), |(n, b), f| (n + 1, b + f.size));
        src.files = files;
        src.bytes = bytes;
    }

    // LZ4 roughly halves text; ask for at least half the size plus a margin.
    let needed = plan.bytes / 2 + (16 << 20);
    if let Some(free) = win::free_space(dir)
        && free < needed
    {
        return Err(AppError::Message(format!(
            "Not enough free space on the drive of \"{}\": about {} MB is needed, {} MB is free.",
            dir.display(),
            needed >> 20,
            free >> 20
        )));
    }

    t.start(Phase::Writing, plan.files.len() as u64, plan.bytes);
    let written = write_archive(&partial, &header, &plan, ctl, &mut t);
    let (manifest, incomplete) = match written {
        Ok(x) => x,
        Err(e) => {
            let _ = fs::remove_file(&partial);
            if ctl.cancelled() {
                return Err(cancelled());
            }
            return Err(AppError::io("write the backup file", dest, e));
        }
    };

    // Never overwrite: an earlier file with this name is kept under a new name.
    let mut replaced_as = None;
    if dest.exists() {
        let keep = replaced_path(dest, &win::local_time().1);
        fs::rename(dest, &keep).map_err(|e| AppError::io("rename the earlier backup", dest, e))?;
        replaced_as = Some(keep.display().to_string());
    }
    fs::rename(&partial, dest).map_err(|e| AppError::io("finish the backup file", dest, e))?;
    let archive_bytes = fs::metadata(dest).map(|m| m.len()).unwrap_or(0);

    let verify = verify::verify(dest, ctl, &mut t).ok();
    let skipped_count = manifest.skipped.len() as u64;
    Ok(BackupReport {
        path: dest.display().to_string(),
        replaced_as,
        files: manifest.files.len() as u64,
        bytes: manifest.total_bytes,
        archive_bytes,
        skipped: manifest.skipped.into_iter().take(MAX_LISTED).collect(),
        skipped_count,
        incomplete: incomplete.into_iter().take(MAX_LISTED).collect(),
        duration_ms: started.elapsed().as_millis() as u64,
        verify,
    })
}

#[cfg(test)]
mod tests;
