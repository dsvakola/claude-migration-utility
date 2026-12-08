//! Application settings, stored as JSON in the app data folder with atomic writes.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::AppError;

pub const FILE_NAME: &str = "settings.json";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    /// Files and folders the user added to the backup by hand.
    pub extra_paths: Vec<String>,
}

impl AppSettings {
    /// Adds paths that are not already listed (case-insensitive, as on Windows).
    /// Returns how many were added.
    pub fn add_paths<I: IntoIterator<Item = String>>(&mut self, paths: I) -> usize {
        let mut added = 0;
        for p in paths {
            let p = p.trim().trim_end_matches(['\\', '/']).to_string();
            if p.is_empty() {
                continue;
            }
            if !self.extra_paths.iter().any(|e| e.eq_ignore_ascii_case(&p)) {
                self.extra_paths.push(p);
                added += 1;
            }
        }
        added
    }

    pub fn remove_path(&mut self, path: &str) -> bool {
        let before = self.extra_paths.len();
        self.extra_paths.retain(|e| !e.eq_ignore_ascii_case(path));
        before != self.extra_paths.len()
    }
}

/// Loads settings; a missing file gives the defaults.
pub fn load(dir: &Path) -> Result<AppSettings, AppError> {
    let path = dir.join(FILE_NAME);
    match fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text).map_err(|e| AppError::Settings(e.to_string())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(AppSettings::default()),
        Err(e) => Err(AppError::io("read", &path, e)),
    }
}

/// Saves settings atomically: write a temporary file, flush it to disk, then rename.
pub fn save(dir: &Path, settings: &AppSettings) -> Result<(), AppError> {
    fs::create_dir_all(dir).map_err(|e| AppError::io("create", dir, e))?;
    let json =
        serde_json::to_vec_pretty(settings).map_err(|e| AppError::Settings(e.to_string()))?;
    write_atomic(&dir.join(FILE_NAME), &json)
}

pub fn write_atomic(target: &Path, bytes: &[u8]) -> Result<(), AppError> {
    let tmp: PathBuf = target.with_extension("json.tmp");
    {
        let mut f = fs::File::create(&tmp).map_err(|e| AppError::io("create", &tmp, e))?;
        f.write_all(bytes)
            .map_err(|e| AppError::io("write", &tmp, e))?;
        f.sync_all().map_err(|e| AppError::io("write", &tmp, e))?;
    }
    fs::rename(&tmp, target).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        AppError::io("save", target, e)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    #[test]
    fn missing_file_gives_defaults() {
        let t = TempDir::new("settings-missing");
        assert_eq!(load(t.path()).expect("load"), AppSettings::default());
    }

    #[test]
    fn save_then_load_round_trips_and_leaves_no_temp_file() {
        let t = TempDir::new("settings-roundtrip");
        let dir = t.path().join("nested");
        let mut s = AppSettings::default();
        s.add_paths([r"E:\Assets\logo.png".to_string()]);
        save(&dir, &s).expect("save");
        assert_eq!(load(&dir).expect("load"), s);
        assert!(!dir.join("settings.json.tmp").exists());

        s.add_paths([r"D:\More".to_string()]);
        save(&dir, &s).expect("save again");
        assert_eq!(load(&dir).expect("load").extra_paths.len(), 2);
    }

    #[test]
    fn damaged_file_is_reported() {
        let t = TempDir::new("settings-damaged");
        fs::write(t.path().join(FILE_NAME), "{ not json").expect("write");
        assert!(matches!(load(t.path()), Err(AppError::Settings(_))));
    }

    #[test]
    fn add_and_remove_ignore_case_and_trailing_slash() {
        let mut s = AppSettings::default();
        assert_eq!(
            s.add_paths(["E:\\Data\\".into(), "e:\\data".into(), "  ".into()]),
            1
        );
        assert_eq!(s.extra_paths, vec!["E:\\Data".to_string()]);
        assert!(s.remove_path("E:\\DATA"));
        assert!(s.extra_paths.is_empty());
    }
}
