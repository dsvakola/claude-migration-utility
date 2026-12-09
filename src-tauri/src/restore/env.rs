//! User environment variables from the backup: preview, apply and undo.
//! PATH is never replaced: missing entries are added to the existing PATH.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
};

use super::mapping::Mapper;
use crate::backup::format::EnvVar;
use crate::scanner::registry::{self, HKEY_CURRENT_USER};

/// Registry key of the user's variables (under HKEY_CURRENT_USER).
pub const USER_ENV_KEY: &str = "Environment";

/// One variable as it would be set on this PC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvPlan {
    pub name: String,
    pub backup_value: String,
    /// Value after the restore (paths mapped; for PATH the merged list).
    pub new_value: String,
    pub current: Option<String>,
    /// Nothing would change.
    pub same: bool,
    pub is_path: bool,
    /// PATH entries that would be added.
    pub added: Vec<String>,
}

/// A change made by a restore, recorded for undo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvChange {
    pub name: String,
    pub old: Option<String>,
    pub old_expand: bool,
    pub new: String,
}

fn is_path(name: &str) -> bool {
    name.eq_ignore_ascii_case("PATH")
}

fn norm(p: &str) -> String {
    p.trim().trim_end_matches('\\').to_ascii_lowercase()
}

/// Adds the entries of `wanted` that `current` lacks, keeping the order of
/// both. Returns the new PATH and the added entries.
pub fn merge_path(current: Option<&str>, wanted: &str) -> (String, Vec<String>) {
    let mut parts: Vec<String> = current
        .unwrap_or("")
        .split(';')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(String::from)
        .collect();
    let mut seen: HashSet<String> = parts.iter().map(|p| norm(p)).collect();
    let mut added = Vec::new();
    for p in wanted.split(';').map(str::trim).filter(|p| !p.is_empty()) {
        if seen.insert(norm(p)) {
            added.push(p.to_string());
        }
    }
    parts.extend(added.iter().cloned());
    (parts.join(";"), added)
}

/// How each backed-up variable would be set. `current` reads this PC's value.
pub fn plan(vars: &[EnvVar], m: &Mapper, current: impl Fn(&str) -> Option<String>) -> Vec<EnvPlan> {
    vars.iter()
        .map(|v| {
            let mapped = m.map_text(&v.value).unwrap_or_else(|| v.value.clone());
            let cur = current(&v.name);
            if is_path(&v.name) {
                let (new_value, added) = merge_path(cur.as_deref(), &mapped);
                EnvPlan {
                    name: v.name.clone(),
                    backup_value: v.value.clone(),
                    same: added.is_empty(),
                    new_value,
                    current: cur,
                    is_path: true,
                    added,
                }
            } else {
                EnvPlan {
                    name: v.name.clone(),
                    backup_value: v.value.clone(),
                    same: cur.as_deref() == Some(mapped.as_str()),
                    new_value: mapped,
                    current: cur,
                    is_path: false,
                    added: Vec::new(),
                }
            }
        })
        .collect()
}

/// Plan for this PC's real user variables.
pub fn plan_for_user(vars: &[EnvVar], m: &Mapper) -> Vec<EnvPlan> {
    plan(vars, m, |n| {
        registry::read_string(HKEY_CURRENT_USER, USER_ENV_KEY, n)
    })
}

/// Sets the chosen variables under `key` (HKEY_CURRENT_USER). Returns the
/// changes made and any problems.
pub fn apply(
    vars: &[EnvVar],
    names: &[String],
    m: &Mapper,
    key: &str,
) -> (Vec<EnvChange>, Vec<String>) {
    let chosen: Vec<EnvVar> = vars
        .iter()
        .filter(|v| names.iter().any(|n| n.eq_ignore_ascii_case(&v.name)))
        .cloned()
        .collect();
    let plans = plan(&chosen, m, |n| {
        registry::read_string(HKEY_CURRENT_USER, key, n)
    });
    let mut changes = Vec::new();
    let mut problems = Vec::new();
    for p in plans.into_iter().filter(|p| !p.same) {
        let old_expand = registry::is_expandable(HKEY_CURRENT_USER, key, &p.name);
        let expand = old_expand || p.new_value.contains('%');
        match registry::write_string(HKEY_CURRENT_USER, key, &p.name, &p.new_value, expand) {
            Ok(()) => changes.push(EnvChange {
                name: p.name,
                old: p.current,
                old_expand,
                new: p.new_value,
            }),
            Err(e) => problems.push(format!("Variable {}: could not be set ({e})", p.name)),
        }
    }
    (changes, problems)
}

/// Puts the variables back as they were before `changes`.
pub fn undo(changes: &[EnvChange], key: &str) -> (u64, Vec<String>) {
    let mut done = 0;
    let mut problems = Vec::new();
    for c in changes.iter().rev() {
        let r = match &c.old {
            Some(old) => registry::write_string(HKEY_CURRENT_USER, key, &c.name, old, c.old_expand),
            None => registry::delete_value(HKEY_CURRENT_USER, key, &c.name),
        };
        match r {
            Ok(()) => done += 1,
            Err(e) => problems.push(format!("Variable {}: could not be put back ({e})", c.name)),
        }
    }
    (done, problems)
}

/// Tells running programs (Explorer, new terminals) that variables changed.
pub fn announce() {
    let text: Vec<u16> = "Environment".encode_utf16().chain(Some(0)).collect();
    // SAFETY: `text` is null-terminated and outlives the call; the timeout
    // keeps a hung window from blocking us.
    unsafe {
        let _ = SendMessageTimeoutW(
            HWND(HWND_BROADCAST.0),
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(text.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            2000,
            None,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::restore::mapping::Rule;

    fn var(n: &str, v: &str) -> EnvVar {
        EnvVar {
            name: n.into(),
            value: v.into(),
        }
    }

    fn mapper() -> Mapper {
        Mapper::new(&[Rule {
            from: r"C:\Users\old".into(),
            to: r"C:\Users\new".into(),
        }])
    }

    #[test]
    fn path_entries_are_added_never_replaced() {
        let (p, added) = merge_path(
            Some(r"C:\Windows;C:\Users\new\.cargo\bin\"),
            r"c:\users\new\.cargo\bin;C:\Users\new\AppData\Local\pnpm;C:\Windows",
        );
        assert_eq!(added, vec![r"C:\Users\new\AppData\Local\pnpm".to_string()]);
        assert_eq!(
            p,
            r"C:\Windows;C:\Users\new\.cargo\bin\;C:\Users\new\AppData\Local\pnpm"
        );
        let (p, _) = merge_path(None, "A;;B");
        assert_eq!(p, "A;B");
    }

    #[test]
    fn plan_maps_paths_and_marks_unchanged_values() {
        let vars = [
            var("PATH", r"C:\Users\old\.cargo\bin;C:\Tools"),
            var("PNPM_HOME", r"C:\Users\old\AppData\Local\pnpm"),
            var("CLAUDE_X", "same"),
        ];
        let p = plan(&vars, &mapper(), |n| match n {
            "PATH" => Some(r"C:\Tools".into()),
            "CLAUDE_X" => Some("same".into()),
            _ => None,
        });
        assert_eq!(p[0].added, vec![r"C:\Users\new\.cargo\bin".to_string()]);
        assert!(!p[0].same);
        assert_eq!(p[1].new_value, r"C:\Users\new\AppData\Local\pnpm");
        assert!(!p[1].same && p[1].current.is_none());
        assert!(p[2].same);
    }

    #[test]
    fn apply_and_undo_in_a_test_key() {
        let key = format!(
            r"Software\VidyasagarAcademy\CMU-Env-Test-{}",
            std::process::id()
        );
        registry::write_string(
            HKEY_CURRENT_USER,
            &key,
            "Path",
            r"%SystemRoot%;C:\Tools",
            true,
        )
        .expect("seed");
        let vars = [
            var("PATH", r"C:\Users\old\.cargo\bin"),
            var("PNPM_HOME", r"C:\Users\old\pnpm"),
            var("NOT_CHOSEN", "x"),
        ];
        let names = vec!["path".to_string(), "PNPM_HOME".to_string()];
        let (changes, problems) = apply(&vars, &names, &mapper(), &key);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(changes.len(), 2);
        assert_eq!(
            registry::read_string(HKEY_CURRENT_USER, &key, "Path").as_deref(),
            Some(r"%SystemRoot%;C:\Tools;C:\Users\new\.cargo\bin")
        );
        assert!(registry::is_expandable(HKEY_CURRENT_USER, &key, "Path"));
        assert_eq!(
            registry::read_string(HKEY_CURRENT_USER, &key, "PNPM_HOME").as_deref(),
            Some(r"C:\Users\new\pnpm")
        );
        assert!(registry::read_string(HKEY_CURRENT_USER, &key, "NOT_CHOSEN").is_none());

        // Applying again changes nothing.
        assert!(apply(&vars, &names, &mapper(), &key).0.is_empty());

        let (done, problems) = undo(&changes, &key);
        assert!(problems.is_empty() && done == 2);
        assert_eq!(
            registry::read_string(HKEY_CURRENT_USER, &key, "Path").as_deref(),
            Some(r"%SystemRoot%;C:\Tools")
        );
        assert!(registry::is_expandable(HKEY_CURRENT_USER, &key, "Path"));
        assert!(registry::read_string(HKEY_CURRENT_USER, &key, "PNPM_HOME").is_none());
        registry::delete_tree(HKEY_CURRENT_USER, &key);
    }
}
