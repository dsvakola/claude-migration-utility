//! Which parts of the Claude folders are worth moving, and which are
//! temporary, rebuildable or sign-in data.

use std::path::Path;

use serde::Serialize;

/// Recommendation for one item. It decides the default check-box state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Advice {
    /// Needed on the new PC; selected by default.
    Include,
    /// Useful but not needed; not selected by default.
    Optional,
    /// Temporary or rebuilt automatically; not selected by default.
    Exclude,
    /// Sign-in tokens or keys; locked until encrypted backups are available.
    Credential,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rule {
    pub advice: Advice,
    pub note: &'static str,
}

const fn rule(advice: Advice, note: &'static str) -> Rule {
    Rule { advice, note }
}

use Advice::{Credential, Exclude, Include, Optional};

pub const CREDENTIAL_NOTE: &str =
    "Sign-in data. Not copied; sign in again on the new PC (encrypted copy planned for v0.5.0)";

/// File names that suggest sign-in tokens or keys.
fn looks_secret(lower_name: &str) -> bool {
    ["token", "credential", "secret", "password", ".key"]
        .iter()
        .any(|w| lower_name.contains(w))
}

/// Entries directly inside `%USERPROFILE%\.claude`.
pub fn claude_code_entry(name: &str) -> Rule {
    let n = name.to_ascii_lowercase();
    match n.as_str() {
        "claude.md" => rule(Include, "Standing instructions (global CLAUDE.md)"),
        "settings.json" => rule(Include, "Claude Code settings"),
        "settings.local.json" => rule(Include, "Local Claude Code settings"),
        "keybindings.json" => rule(Include, "Keyboard shortcuts"),
        "skills" => rule(Include, "Skills"),
        "agents" => rule(Include, "Custom agents"),
        "commands" => rule(Include, "Slash commands"),
        "rules" => rule(Include, "Rules"),
        "hooks" => rule(Include, "Hooks"),
        "output-styles" => rule(Include, "Output styles"),
        "plugins" => rule(Include, "Installed plugins and marketplaces"),
        "projects" => rule(Include, "Session history and project memory"),
        "todos" => rule(Include, "Task lists"),
        "plans" => rule(Include, "Saved plans"),
        "memory" => rule(Include, "Memory"),
        "file-history" => rule(Include, "Edit history used to rewind changes"),
        "uploads" => rule(Include, "Files attached to sessions"),
        "state" => rule(Include, "Saved state"),
        ".claude.json" => rule(Include, "Settings"),
        "backups" => rule(Optional, "Automatic backups made by Claude Code"),
        ".credentials.json" => rule(Credential, CREDENTIAL_NOTE),
        "cache"
        | "downloads"
        | "shell-snapshots"
        | "session-env"
        | "sessions"
        | "statsig"
        | "telemetry"
        | "ide"
        | "debug"
        | "logs"
        | "paste-cache"
        | "image-cache"
        | "bridge-spawn"
        | "spares"
        | ".last-cleanup"
        | "mcp-needs-auth-cache.json" => {
            rule(Exclude, "Temporary data, created again automatically")
        }
        _ if looks_secret(&n) => rule(Credential, CREDENTIAL_NOTE),
        _ if n.contains(".bak") => rule(Optional, "Backup copy"),
        _ if n.ends_with(".lock") || n.ends_with(".tmp") => {
            rule(Exclude, "Temporary data, created again automatically")
        }
        _ => rule(Include, "Other Claude Code data"),
    }
}

/// Entries directly inside the Claude Desktop data folder.
pub fn desktop_entry(name: &str) -> Rule {
    let n = name.to_ascii_lowercase();
    match n.as_str() {
        "claude_desktop_config.json" => rule(Include, "MCP servers and desktop preferences"),
        "config.json" => rule(
            Include,
            "App settings (sign-in tokens inside will be removed from the backup)",
        ),
        "claude extensions" => rule(Include, "Installed desktop extensions"),
        "claude extensions settings" => rule(Include, "Desktop extension settings"),
        "claude-code-sessions" => rule(Include, "Code tab sessions"),
        "local-agent-mode-sessions" => rule(Include, "Cowork sessions"),
        "scratch-workspaces" => rule(Include, "Cowork working files"),
        "side-session-notes" => rule(Include, "Session notes"),
        "spaces-present" => rule(Include, "Cowork spaces"),
        "plugin-list" => rule(Include, "Plugin list"),
        "git-worktrees.json" => rule(Include, "Git worktree list"),
        "mcp-user-tool-toggles.json" => rule(Include, "MCP tool switches"),
        "custom dictionary.txt" => rule(Include, "Spelling dictionary"),
        "window-state.json" => rule(Include, "Window position"),
        "preferences" | "local state" => rule(Include, "Browser-engine preferences"),
        "network" | "local storage" | "session storage" | "indexeddb" | "webstorage"
        | "partitions" => rule(Credential, CREDENTIAL_NOTE),
        "vm_bundles" | "claude-code-vm" => rule(
            Exclude,
            "Virtual-machine images, downloaded again when needed",
        ),
        "claude-code" | "claude-code-spare" => rule(
            Exclude,
            "Built-in Claude Code program, installed again automatically",
        ),
        "cache"
        | "code cache"
        | "gpucache"
        | "gpupersistentcache"
        | "grshadercache"
        | "shadercache"
        | "dawngraphitecache"
        | "dawnwebgpucache"
        | "shared dictionary"
        | "crashpad"
        | "logs"
        | "sentry"
        | "fcache"
        | "rpm"
        | "downloads-under-way"
        | "git-shadow"
        | "lockfile"
        | "dips"
        | "dips-wal"
        | "file system"
        | "extension state"
        | "terminal-shell-integration"
        | "last-good-load.json"
        | "last-run-marks.json"
        | "ready-for-second-start"
        | "launch-image-pages.json"
        | "plan-usage-history.json"
        | "remote-control-state.json"
        | "remote-file-download-parts.json"
        | "ssh-remote-server-state.json"
        | "ant-device-registry.json"
        | "extensions-blocklist.json"
        | "declarative_performance_observer.db" => rule(
            Exclude,
            "Cache or temporary data, created again automatically",
        ),
        _ if looks_secret(&n) => rule(Credential, CREDENTIAL_NOTE),
        "ant-did" | "blob_storage" | "claude-code-image-pages.json" => rule(
            Exclude,
            "Cache or temporary data, created again automatically",
        ),
        _ if n.starts_with(".user-data-left") || n.ends_with("-journal") => rule(
            Exclude,
            "Cache or temporary data, created again automatically",
        ),
        _ if n.starts_with("cowork-") => rule(Include, "Cowork settings"),
        _ => rule(Include, "Other Claude Desktop data"),
    }
}

/// Rebuildable folders skipped inside project folders.
pub fn project_excluded_dir(parent: &Path, name: &str) -> bool {
    match name {
        "node_modules" | ".pnpm-store" | "dist" | "dist-ssr" | ".vite" | ".next" | ".nuxt"
        | ".turbo" | ".parcel-cache" | "__pycache__" | ".pytest_cache" | ".mypy_cache"
        | ".gradle" | ".dart_tool" => true,
        "target" => parent.join("Cargo.toml").is_file(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    #[test]
    fn claude_code_rules() {
        assert_eq!(claude_code_entry("CLAUDE.md").advice, Include);
        assert_eq!(claude_code_entry("projects").advice, Include);
        assert_eq!(claude_code_entry(".credentials.json").advice, Credential);
        assert_eq!(claude_code_entry("shell-snapshots").advice, Exclude);
        assert_eq!(
            claude_code_entry("CLAUDE.md.bak-2026-12-04").advice,
            Optional
        );
        assert_eq!(claude_code_entry("something-new").advice, Include);
    }

    #[test]
    fn desktop_rules() {
        assert_eq!(desktop_entry("claude_desktop_config.json").advice, Include);
        assert_eq!(desktop_entry("vm_bundles").advice, Exclude);
        assert_eq!(desktop_entry("Code Cache").advice, Exclude);
        assert_eq!(desktop_entry("Local Storage").advice, Credential);
        assert_eq!(desktop_entry("cowork-enabled-cli-ops.json").advice, Include);
        assert_eq!(desktop_entry("buddy-tokens.json").advice, Credential);
        assert_eq!(desktop_entry("blob_storage").advice, Exclude);
        assert_eq!(desktop_entry(".user-data-left.claude_abc").advice, Exclude);
    }

    #[test]
    fn target_is_excluded_only_in_rust_projects() {
        let t = TempDir::new("rules-target");
        let rust = t.dir("rust");
        t.file("rust/Cargo.toml", 1);
        let other = t.dir("other");
        assert!(project_excluded_dir(&rust, "target"));
        assert!(!project_excluded_dir(&other, "target"));
        assert!(project_excluded_dir(&other, "node_modules"));
        assert!(!project_excluded_dir(&other, "src"));
    }
}
