//! Maps paths of the old PC to the new PC: user profile and drive letters.
//! Used for target folders, for paths written inside settings files, and
//! for the history folder names of Claude Code (`E--Claude-Edita`).

use serde::{Deserialize, Serialize};

/// One mapping: everything under `from` goes under `to`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    pub from: String,
    pub to: String,
}

/// Windows form without a trailing separator (a drive root keeps `E:\`).
pub fn clean(p: &str) -> String {
    let mut s = p.trim().replace('/', "\\");
    while s.len() > 3 && s.ends_with('\\') {
        s.pop();
    }
    if s.len() == 2 && s.ends_with(':') {
        s.push('\\');
    }
    if s.as_bytes().get(1) == Some(&b':') {
        s[..1].make_ascii_uppercase();
    }
    s
}

/// Claude Code's folder name for a project path: every character that is
/// not an ASCII letter or digit becomes `-`.
pub fn encode_project_dir(path: &str) -> String {
    path.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

#[derive(Debug, Clone)]
pub struct Mapper {
    /// Longest `from` first, so the user profile wins over its drive.
    rules: Vec<Rule>,
}

fn is_sep(c: Option<char>) -> bool {
    matches!(c, None | Some('\\') | Some('/'))
}

impl Mapper {
    pub fn new(rules: &[Rule]) -> Self {
        let mut rules: Vec<Rule> = rules
            .iter()
            .map(|r| Rule {
                from: clean(&r.from),
                to: clean(&r.to),
            })
            .filter(|r| {
                !r.from.is_empty() && !r.to.is_empty() && !r.from.eq_ignore_ascii_case(&r.to)
            })
            .collect();
        rules.sort_by_key(|r| std::cmp::Reverse(r.from.len()));
        Self { rules }
    }

    /// Maps a whole path. Paths no rule covers are returned unchanged.
    pub fn map_path(&self, path: &str) -> String {
        let p = clean(path);
        for r in &self.rules {
            let from = r.from.trim_end_matches('\\');
            if p.len() >= from.len()
                && p.is_char_boundary(from.len())
                && p[..from.len()].eq_ignore_ascii_case(from)
                && is_sep(p[from.len()..].chars().next())
            {
                let rest = p[from.len()..].trim_start_matches('\\');
                let to = r.to.trim_end_matches('\\');
                return if rest.is_empty() {
                    clean(&r.to)
                } else {
                    format!("{to}\\{rest}")
                };
            }
        }
        p
    }

    /// Replaces old paths inside a text (settings files, CLAUDE.md). Paths
    /// written with `\`, `/` or JSON-escaped `\\` are all found and the
    /// style of the text is kept. One left-to-right pass, so a replaced
    /// path is never replaced again. Returns None when nothing changed.
    pub fn map_text(&self, text: &str) -> Option<String> {
        let mut pats: Vec<(String, String, &str)> = Vec::new();
        for r in &self.rules {
            let from = r.from.trim_end_matches('\\');
            let to = r.to.trim_end_matches('\\');
            for sep in ["\\\\", "\\", "/"] {
                pats.push((
                    from.replace('\\', sep).to_ascii_lowercase(),
                    to.replace('\\', sep),
                    sep,
                ));
            }
        }
        let lower = text.to_ascii_lowercase();
        let mut out = String::with_capacity(text.len());
        let (mut i, mut last, mut changed) = (0usize, 0usize, false);
        'scan: while i < text.len() {
            if text.is_char_boundary(i) {
                let before_ok = text[..i]
                    .chars()
                    .next_back()
                    .is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
                if before_ok {
                    for (from, to, sep) in &pats {
                        if !lower[i..].starts_with(from.as_str()) {
                            continue;
                        }
                        let end = i + from.len();
                        let rest = &text[end..];
                        let after_ok = rest.is_empty()
                            || rest.starts_with(sep)
                            || rest.starts_with([
                                '"', '\'', '`', ' ', '\t', '\r', '\n', ')', ']', ',', ';',
                            ]);
                        if after_ok {
                            out.push_str(&text[last..i]);
                            out.push_str(to);
                            last = end;
                            i = end;
                            changed = true;
                            continue 'scan;
                        }
                    }
                }
            }
            i += 1;
        }
        if !changed {
            return None;
        }
        out.push_str(&text[last..]);
        Some(out)
    }

    /// Maps a Claude Code history folder name (`E--Claude-Edita`).
    pub fn map_project_dir(&self, name: &str) -> String {
        for r in &self.rules {
            let from = encode_project_dir(r.from.trim_end_matches('\\'));
            let to = encode_project_dir(r.to.trim_end_matches('\\'));
            if name.len() >= from.len()
                && name.is_char_boundary(from.len())
                && name[..from.len()].eq_ignore_ascii_case(&from)
                && matches!(name[from.len()..].chars().next(), None | Some('-'))
            {
                return format!("{to}{}", &name[from.len()..]);
            }
        }
        name.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m() -> Mapper {
        Mapper::new(&[
            Rule {
                from: r"C:\Users\VRA".into(),
                to: r"C:\Users\Prof".into(),
            },
            Rule {
                from: "E:".into(),
                to: r"D:\".into(),
            },
            Rule {
                from: r"H:\".into(),
                to: r"C:\Drive H".into(),
            },
        ])
    }

    #[test]
    fn maps_whole_paths() {
        let m = m();
        assert_eq!(m.map_path(r"E:\Claude\Edita"), r"D:\Claude\Edita");
        assert_eq!(m.map_path("e:/claude/x"), r"D:\claude\x");
        assert_eq!(m.map_path(r"H:\Claude"), r"C:\Drive H\Claude");
        assert_eq!(m.map_path(r"H:\"), r"C:\Drive H");
        assert_eq!(
            m.map_path(r"C:\Users\VRA\.claude"),
            r"C:\Users\Prof\.claude"
        );
        assert_eq!(
            m.map_path(r"C:\Users\VRAX\a"),
            r"C:\Users\VRAX\a",
            "not a prefix match"
        );
        assert_eq!(m.map_path(r"F:\Other"), r"F:\Other");
    }

    #[test]
    fn maps_paths_inside_text_in_every_style() {
        let m = m();
        let json = r#"{"projects":{"E:/Claude/Edita":{}},"cmd":"C:\\Users\\VRA\\bin\\x.exe","logo":"E:\Software\logo.png","keep":"CODE:/x","user":"C:\\Users\\VRAX"}"#;
        let out = m.map_text(json).expect("changed");
        assert!(out.contains(r#""D:/Claude/Edita""#), "{out}");
        assert!(out.contains(r#""C:\\Users\\Prof\\bin\\x.exe""#), "{out}");
        assert!(out.contains(r#""D:\Software\logo.png""#), "{out}");
        assert!(out.contains("CODE:/x"), "{out}");
        assert!(out.contains(r#""C:\\Users\\VRAX""#), "{out}");
        assert!(m.map_text("no paths here").is_none());
        // A rule whose target starts with its source is applied once only.
        let grow = Mapper::new(&[Rule {
            from: "E:".into(),
            to: r"E:\Old".into(),
        }]);
        assert_eq!(
            grow.map_text(r#""E:\x" E:/y"#).as_deref(),
            Some(r#""E:\Old\x" E:/Old/y"#)
        );
    }

    #[test]
    fn maps_history_folder_names() {
        let m = m();
        assert_eq!(
            encode_project_dir(r"E:\Claude\Relax - Tauri"),
            "E--Claude-Relax---Tauri"
        );
        assert_eq!(
            m.map_project_dir("E--Claude-Relax---Tauri"),
            "D--Claude-Relax---Tauri"
        );
        assert_eq!(
            m.map_project_dir("H--Claude-9-zip"),
            "C--Drive-H-Claude-9-zip"
        );
        assert_eq!(
            m.map_project_dir("C--Users-VRA-AppData-Local-x"),
            "C--Users-Prof-AppData-Local-x"
        );
        assert_eq!(m.map_project_dir("C--Users-VRAX"), "C--Users-VRAX");
        assert_eq!(m.map_project_dir("F--x"), "F--x");
    }
}
