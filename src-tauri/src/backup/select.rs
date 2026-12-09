//! Turns the items ticked in the scan tree into backup sources.

use std::collections::HashSet;

use super::format::{EnvVar, SourceInfo, SourceKind, ToolInfo};
use crate::scanner::{ItemKind, ScanItem, ScanReport};

#[derive(Debug, Default)]
pub struct Selection {
    pub sources: Vec<SourceInfo>,
    pub tools: Vec<ToolInfo>,
    pub environment: Vec<EnvVar>,
}

/// Collects the ticked items. Locked items (sign-in data, missing folders)
/// are never taken, even if their id is sent. `env` holds the current user
/// variables (name, value).
pub fn select(report: &ScanReport, ids: &[String], env: &[(String, String)]) -> Selection {
    let wanted: HashSet<&str> = ids.iter().map(String::as_str).collect();
    let mut out = Selection::default();
    fn walk(
        group: &str,
        item: &ScanItem,
        wanted: &HashSet<&str>,
        env: &[(String, String)],
        out: &mut Selection,
    ) {
        if !item.children.is_empty() {
            for c in &item.children {
                walk(group, c, wanted, env, out);
            }
            return;
        }
        if item.locked || item.missing || !wanted.contains(item.id.as_str()) {
            return;
        }
        match item.kind {
            ItemKind::File | ItemKind::Folder => out.sources.push(SourceInfo {
                index: out.sources.len() as u32,
                id: item.id.clone(),
                group: group.to_string(),
                label: item.label.clone(),
                path: item.path.clone(),
                kind: if item.kind == ItemKind::File {
                    SourceKind::File
                } else {
                    SourceKind::Folder
                },
                skip_rebuildable: item.skip_rebuildable,
                files: 0,
                bytes: 0,
            }),
            ItemKind::Tool => out.tools.push(ToolInfo {
                id: item.id.trim_start_matches("tools:").to_string(),
                name: item.label.clone(),
                note: item.note.clone(),
                path: item.path.clone(),
            }),
            ItemKind::Variable => {
                let name = item.id.trim_start_matches("env:");
                if let Some((n, v)) = env.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)) {
                    out.environment.push(EnvVar {
                        name: n.clone(),
                        value: v.clone(),
                    });
                }
            }
        }
    }
    for g in &report.groups {
        for item in &g.items {
            walk(g.id, item, &wanted, env, &mut out);
        }
    }
    out
}
