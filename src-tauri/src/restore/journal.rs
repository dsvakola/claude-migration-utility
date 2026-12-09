//! Record of one restore, kept in the app data folder, so it can be undone.
//!
//! `restores\<id>\journal.json` lists every file the restore wrote. A file
//! that already existed was first copied to `restores\<id>\saved\<n>`.
//! Undo puts those copies back and moves the files the restore created to
//! `restores\<id>\undone\`. Nothing is ever deleted.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::env::{self, EnvChange};
use crate::error::AppError;

pub const FILE_NAME: &str = "journal.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub target: String,
    /// Copy of the file that was there before (None: the restore created it).
    pub saved: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Journal {
    pub id: String,
    pub backup: String,
    pub created_local: String,
    pub source_computer: String,
    pub finished: bool,
    pub undone: bool,
    pub entries: Vec<Entry>,
    /// Folders the restore created, outermost first.
    pub created_dirs: Vec<String>,
    /// User variables the restore set, with their earlier values.
    #[serde(default)]
    pub env: Vec<EnvChange>,
    /// Registry key the variables were written to.
    #[serde(default = "default_env_key")]
    pub env_key: String,
}

fn default_env_key() -> String {
    env::USER_ENV_KEY.to_string()
}

/// Short description for the list of earlier restores.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JournalSummary {
    pub id: String,
    pub dir: String,
    pub backup: String,
    pub created_local: String,
    pub source_computer: String,
    pub files: u64,
    pub replaced: u64,
    pub variables: u64,
    /// Disk space the record uses (its saved copies and moved-aside files).
    pub bytes: u64,
    pub finished: bool,
    pub undone: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UndoReport {
    pub put_back: u64,
    pub moved_aside: u64,
    pub folders_removed: u64,
    pub variables_restored: u64,
    pub undone_dir: String,
    pub problems: Vec<String>,
}

/// Writes `bytes` to `path` safely: temporary file, flush, then rename.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)
}

impl Journal {
    pub fn save(&self, dir: &Path) -> Result<(), AppError> {
        let bytes = serde_json::to_vec_pretty(self)
            .map_err(|e| AppError::Message(format!("Could not record the restore: {e}")))?;
        write_atomic(&dir.join(FILE_NAME), &bytes)
            .map_err(|e| AppError::io("save the restore record", dir, e))
    }

    pub fn load(dir: &Path) -> Result<Self, AppError> {
        let path = dir.join(FILE_NAME);
        let bytes =
            fs::read(&path).map_err(|e| AppError::io("read the restore record", &path, e))?;
        serde_json::from_slice(&bytes)
            .map_err(|e| AppError::Message(format!("The restore record is damaged: {e}")))
    }

    fn summary(&self, dir: &Path) -> JournalSummary {
        JournalSummary {
            id: self.id.clone(),
            dir: dir.display().to_string(),
            backup: self.backup.clone(),
            created_local: self.created_local.clone(),
            source_computer: self.source_computer.clone(),
            files: self.entries.len() as u64,
            replaced: self.entries.iter().filter(|e| e.saved.is_some()).count() as u64,
            variables: self.env.len() as u64,
            bytes: dir_size(dir),
            finished: self.finished,
            undone: self.undone,
        }
    }
}

fn dir_size(dir: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => dir_size(&e.path()),
            Ok(_) => e.metadata().map(|m| m.len()).unwrap_or(0),
            Err(_) => 0,
        })
        .sum()
}

/// Moves a file or folder to the Recycle Bin. Windows asks first if it
/// cannot be recycled (for example, too large for the bin).
pub fn to_recycle_bin(path: &Path) -> Result<(), AppError> {
    use windows::Win32::UI::Shell::{
        FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_WANTNUKEWARNING, SHFILEOPSTRUCTW,
        SHFileOperationW,
    };
    use windows::core::PCWSTR;
    // The list of paths ends with two null characters.
    let from: Vec<u16> = path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain([0, 0])
        .collect();
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from.as_ptr()),
        fFlags: (FOF_ALLOWUNDO.0 | FOF_NOCONFIRMATION.0 | FOF_WANTNUKEWARNING.0) as u16,
        ..Default::default()
    };
    // SAFETY: `from` is double-null-terminated and outlives the call.
    let rc = unsafe { SHFileOperationW(&mut op) };
    if rc != 0 {
        return Err(AppError::Message(format!(
            "\"{}\" could not be moved to the Recycle Bin (error {rc}).",
            path.display()
        )));
    }
    if op.fAnyOperationsAborted.as_bool() || path.exists() {
        return Err(AppError::Message(
            "Removing the restore record was stopped. Nothing was removed.".into(),
        ));
    }
    Ok(())
}

/// Moves a restore record to the Recycle Bin. After this, that restore can
/// no longer be undone.
pub fn remove(dir: &Path) -> Result<(), AppError> {
    Journal::load(dir)?;
    to_recycle_bin(dir)
}

/// Earlier restores, newest first.
pub fn list(root: &Path) -> Vec<JournalSummary> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out: Vec<JournalSummary> = entries
        .flatten()
        .filter_map(|e| {
            let dir = e.path();
            Journal::load(&dir).ok().map(|j| j.summary(&dir))
        })
        .collect();
    out.sort_by(|a, b| b.id.cmp(&a.id));
    out
}

/// Moves a file, also across drives (copy, then remove the original).
fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    fs::copy(from, to)?;
    fs::remove_file(from)
}

/// Undoes a restore: earlier files are put back, files the restore created
/// are moved to the `undone` folder of the record, and empty folders the
/// restore created are removed.
pub fn undo(dir: &Path) -> Result<UndoReport, AppError> {
    let mut j = Journal::load(dir)?;
    if j.undone {
        return Err(AppError::Message(
            "This restore has already been undone.".into(),
        ));
    }
    let undone_dir = dir.join("undone");
    let mut r = UndoReport {
        undone_dir: undone_dir.display().to_string(),
        ..UndoReport::default()
    };
    for (n, e) in j.entries.iter().enumerate().rev() {
        let target = PathBuf::from(&e.target);
        let name = target
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let aside = undone_dir.join(format!("{n}")).join(name);
        let result = match &e.saved {
            // The current file (perhaps edited since the restore) is moved
            // aside first, then the earlier version is put back.
            Some(saved) => {
                let tmp = target.with_extension("cmu-undo-tmp");
                fs::copy(saved, &tmp)
                    .and_then(|_| {
                        if target.exists() {
                            move_file(&target, &aside)?;
                            r.moved_aside += 1;
                        }
                        fs::rename(&tmp, &target)
                    })
                    .map(|_| r.put_back += 1)
            }
            None if target.exists() => move_file(&target, &aside).map(|_| r.moved_aside += 1),
            None => Ok(()),
        };
        if let Err(err) = result {
            r.problems.push(format!("{}: {err}", e.target));
        }
    }
    if !j.env.is_empty() {
        let (done, problems) = env::undo(&j.env, &j.env_key);
        r.variables_restored = done;
        r.problems.extend(problems);
        if j.env_key == env::USER_ENV_KEY {
            env::announce();
        }
    }
    for d in j.created_dirs.iter().rev() {
        if fs::remove_dir(d).is_ok() {
            r.folders_removed += 1;
        }
    }
    j.undone = true;
    j.save(dir)?;
    Ok(r)
}
