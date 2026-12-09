//! Reads a backup file back and checks every file against its hash.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufReader, Read};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;

use super::control::{Control, Phase, Tracker};
use super::format::{FILES_DIR, HEADER_NAME, Header, MANIFEST_NAME, Manifest, entry_name};
use crate::error::AppError;

const MAX_PROBLEMS: usize = 50;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyReport {
    pub ok: bool,
    pub files: u64,
    pub bytes: u64,
    pub problems: Vec<String>,
    pub header: Option<Header>,
    pub skipped_when_made: u64,
    pub incomplete_when_made: u64,
}

/// Counts bytes read from the compressed file, for progress.
struct Counting<R> {
    inner: R,
    count: Arc<AtomicU64>,
}

impl<R: Read> Read for Counting<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.count.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

/// Opens a backup and returns its header (the first entry) without reading
/// the rest.
pub fn read_header(path: &Path) -> Result<Header, AppError> {
    let file = File::open(path).map_err(|e| AppError::io("open", path, e))?;
    let dec = lz4_flex::frame::FrameDecoder::new(BufReader::new(file));
    let mut archive = tar::Archive::new(dec);
    let damaged =
        |e: io::Error| AppError::Message(format!("This is not a readable backup file ({e})."));
    let mut entries = archive.entries().map_err(damaged)?;
    let mut first = entries
        .next()
        .ok_or_else(|| AppError::Message("The backup file is empty.".into()))?
        .map_err(damaged)?;
    let name = first
        .path()
        .map_err(damaged)?
        .to_string_lossy()
        .into_owned();
    if name != HEADER_NAME {
        return Err(AppError::Message(
            "This file is not a Claude Migration Utility backup.".into(),
        ));
    }
    let mut text = Vec::new();
    first.read_to_end(&mut text).map_err(damaged)?;
    serde_json::from_slice(&text)
        .map_err(|e| AppError::Message(format!("The backup description is damaged ({e}).")))
}

/// Checks the whole backup. Returns `Err` only when cancelled or the file
/// cannot be opened; damage is reported in the result.
pub fn verify(
    path: &Path,
    ctl: &Control<'_>,
    t: &mut Tracker<'_>,
) -> Result<VerifyReport, AppError> {
    verify_full(path, ctl, t).map(|(r, _)| r)
}

/// Like [`verify`], and also returns the file list when it could be read.
pub fn verify_full(
    path: &Path,
    ctl: &Control<'_>,
    t: &mut Tracker<'_>,
) -> Result<(VerifyReport, Option<Manifest>), AppError> {
    let file = File::open(path).map_err(|e| AppError::io("open", path, e))?;
    let total = file.metadata().map(|m| m.len()).unwrap_or(0);
    let count = Arc::new(AtomicU64::new(0));
    let reader = Counting {
        inner: BufReader::with_capacity(1 << 20, file),
        count: Arc::clone(&count),
    };
    let mut archive = tar::Archive::new(lz4_flex::frame::FrameDecoder::new(reader));
    t.start(Phase::Verifying, 0, total);

    let mut report = VerifyReport {
        ok: false,
        files: 0,
        bytes: 0,
        problems: Vec::new(),
        header: None,
        skipped_when_made: 0,
        incomplete_when_made: 0,
    };
    let mut manifest: Option<Manifest> = None;
    let mut seen: HashMap<String, (String, u64)> = HashMap::new();
    let mut buf = vec![0u8; 256 * 1024];

    let outcome: io::Result<()> = (|| {
        for entry in archive.entries()? {
            let mut entry = entry?;
            let name = entry.path()?.to_string_lossy().replace('\\', "/");
            if name == HEADER_NAME || name == MANIFEST_NAME {
                let mut text = Vec::new();
                entry.read_to_end(&mut text)?;
                if name == HEADER_NAME {
                    report.header = serde_json::from_slice(&text).ok();
                } else {
                    manifest = serde_json::from_slice(&text).ok();
                }
                continue;
            }
            if !name.starts_with(&format!("{FILES_DIR}/")) {
                continue;
            }
            t.current(&name);
            let mut hasher = blake3::Hasher::new();
            let mut size = 0u64;
            loop {
                ctl.wait()?;
                let n = entry.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
                size += n as u64;
                t.set_bytes(count.load(Ordering::Relaxed));
            }
            t.file_done();
            seen.insert(name, (hasher.finalize().to_hex().to_string(), size));
        }
        Ok(())
    })();

    if let Err(e) = outcome {
        if ctl.cancelled() {
            return Err(AppError::Message("Verification was cancelled.".into()));
        }
        report.problems.push(format!(
            "The file is damaged and could not be read to the end ({e})."
        ));
    }
    t.set_bytes(total);
    t.send();

    if report.header.is_none() {
        report
            .problems
            .push("The backup description (backup.json) is missing or damaged.".into());
    }
    let Some(manifest) = manifest else {
        report
            .problems
            .push("The file list (manifest.json) is missing: the backup was not finished.".into());
        return Ok((report, None));
    };
    report.skipped_when_made = manifest.skipped.len() as u64;
    for f in &manifest.files {
        if f.incomplete {
            report.incomplete_when_made += 1;
        }
        let name = entry_name(f.source, &f.path);
        match seen.remove(&name) {
            None => report.problems.push(format!("Missing: {name}")),
            Some((hash, size)) => {
                if hash != f.blake3 || size != f.size {
                    report.problems.push(format!("Changed or damaged: {name}"));
                } else {
                    report.files += 1;
                    report.bytes += size;
                }
            }
        }
        if report.problems.len() >= MAX_PROBLEMS {
            break;
        }
    }
    for name in seen
        .into_keys()
        .take(MAX_PROBLEMS.saturating_sub(report.problems.len()))
    {
        report
            .problems
            .push(format!("Not in the file list: {name}"));
    }
    report.ok = report.problems.is_empty();
    Ok((report, Some(manifest)))
}
