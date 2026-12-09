//! The `.vsab` backup file: an LZ4-compressed tar stream.
//!
//! * `backup.json`   – first entry: where the backup comes from and what it holds
//! * `files/<n>/...` – the files of source number `n`, paths relative to it
//! * `manifest.json` – last entry: every file with its size and BLAKE3 hash

use serde::{Deserialize, Serialize};

pub const FORMAT: u32 = 1;
pub const EXTENSION: &str = "vsab";
pub const HEADER_NAME: &str = "backup.json";
pub const MANIFEST_NAME: &str = "manifest.json";
pub const FILES_DIR: &str = "files";

/// Name of a file's entry inside the archive.
pub fn entry_name(source: u32, rel: &str) -> String {
    format!("{FILES_DIR}/{source}/{rel}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    File,
    Folder,
}

/// One selected file or folder of the old PC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceInfo {
    pub index: u32,
    pub id: String,
    pub group: String,
    pub label: String,
    pub path: String,
    pub kind: SourceKind,
    pub skip_rebuildable: bool,
    /// Files and bytes of this source in the backup (0 in older backups).
    #[serde(default)]
    pub files: u64,
    #[serde(default)]
    pub bytes: u64,
}

/// A developer tool to install on the new PC (only the name is saved).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolInfo {
    pub id: String,
    pub name: String,
    pub note: String,
    pub path: String,
}

/// A user environment variable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvVar {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Header {
    pub format: u32,
    pub app_version: String,
    pub created_ms: u64,
    /// Local date and time, for display ("2026-12-08 15:40").
    pub created_local: String,
    pub computer_name: String,
    pub user_name: String,
    pub home: String,
    pub sources: Vec<SourceInfo>,
    pub tools: Vec<ToolInfo>,
    pub environment: Vec<EnvVar>,
    pub planned_files: u64,
    pub planned_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileEntry {
    pub source: u32,
    /// Path relative to the source, with forward slashes.
    pub path: String,
    pub size: u64,
    pub modified_ms: u64,
    pub blake3: String,
    /// The file shrank or could not be read to the end while it was being
    /// copied; the missing part was filled with zeros. Not restored.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub incomplete: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Skipped {
    pub path: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub format: u32,
    pub files: Vec<FileEntry>,
    pub skipped: Vec<Skipped>,
    pub total_bytes: u64,
}
