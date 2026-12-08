# Claude Migration Utility — Development Plan (v0.0.1 draft)

Developed by Prof. Dattaraj S. Vidyasagar & Prof. Yash D. Vidyasagar, for Vidyasagar Academy
https://vsa.edu.in/software/ · softinquiry@vsa.edu.in

## 1. Goal
One portable Windows app that **backs up the complete Claude environment** of this PC into a single file, and **restores it on a clean Windows 10/11 PC** so everything works as before, with no manual steps beyond signing in.

Two modes in one EXE: **Backup** (old PC) and **Restore** (new PC).

## 2. What "the Claude environment" contains (to be captured)

| # | Item | Windows location | Notes |
|---|------|------------------|-------|
| 1 | Claude Code user folder | `%USERPROFILE%\.claude\` | settings.json, CLAUDE.md (standing instructions), skills, agents, commands, rules, plugins, hooks, keybindings, session history (`projects\`), todos, plans |
| 2 | Claude Code global state | `%USERPROFILE%\.claude.json` | MCP servers (user scope), per-project trust/state, preferences |
| 3 | Claude Desktop app data | `%APPDATA%\Claude\` (or MSIX: `%LOCALAPPDATA%\Packages\Claude_*\LocalCache\Roaming\Claude\`) | claude_desktop_config.json (MCP servers), extensions, Cowork data, preferences. Caches/logs excluded |
| 4 | Project folders | User-selected (e.g. `E:\Software\Claude\...`) | Source, CLAUDE.md, `.claude\`, `.mcp.json`. Excludes `node_modules`, `target`, `dist` (rebuildable) by default |
| 5 | Shared assets | e.g. `E:\Software\Claude\logo.png` | Any extra files/folders the user adds |
| 6 | Developer tool list | Detected | Node.js, pnpm, Rust (rustup, MSVC target), Git, VS Code, Python, GitHub CLI, Visual Studio Build Tools, WebView2 — reinstalled on the new PC via winget |
| 7 | Git identity | `%USERPROFILE%\.gitconfig` | Optional |
| 8 | Environment variables | User PATH and Claude-related variables | Optional, shown for review before applying |

**Not needed:** claude.ai account data (chats, Projects, personal preferences, memory). These live in the cloud and come back after sign-in.

**Credentials (sign-in tokens, API keys inside MCP configs):** off by default. If enabled, the backup is encrypted with a password (AES-256-GCM, Argon2id key). Default advice: sign in again on the new PC.

## 3. Key technical problems and solutions

1. **Path remapping.** Usernames and drive letters may differ on the new PC (e.g. `E:` missing, `C:\Users\Old` → `C:\Users\New`). The app builds a path map, shows it to the user (editable), and rewrites paths in JSON configs and in the encoded folder names under `.claude\projects\` (e.g. `E--Software-Claude-...`).
2. **Files in use.** Claude Desktop / Claude Code must be closed. The app detects running Claude processes and asks the user to close them (or closes them on request).
3. **Safe restore.** Before writing, existing files on the new PC are backed up to a timestamped rollback folder. One-click "Undo restore".
4. **Integrity.** Every file is hashed (BLAKE3) in a manifest; restore verifies hashes and reports any mismatch.
5. **Large folders.** Streaming LZ4 compression (pure Rust; about 11x faster than pure-Rust zstd) inside one archive file (`.vsab`, a tar stream), with progress, pause and cancel. Window never freezes.
6. **Desktop app variant.** Detects standard installer vs MSIX (Store) install and uses the right data folder on both PCs.

## 4. User flow

**Backup (old PC):** Scan → tree view of everything found with sizes, checkboxes (sensible defaults) → choose options (include history, credentials + password, exclusions) → choose destination (USB, OneDrive, any folder) → progress → summary report.

**Restore (new PC):** Open backup file → shows source PC info and contents → "Prerequisites" page: missing tools listed, install with winget one by one with progress → path-mapping page → select items → restore with progress → verify → final checklist (install Claude Desktop/Claude Code if missing, sign in, open a project to test).

Additional: **Verify backup** (check a file without restoring), **Compare** (what differs between backup and this PC), log viewer.

## 5. Architecture (standing stack)
- Tauri v2 + Rust backend + vanilla TypeScript (strict) + Vite, pnpm only.
- Rust commands: `scan_environment`, `create_backup`, `inspect_backup`, `verify_backup`, `plan_restore`, `restore`, `undo_restore`, `detect_prerequisites`, `install_prerequisite`, `get_app_info`.
- Long tasks on background threads, progress through `tauri::ipc::Channel`, pause/cancel via atomic flags.
- Crates (minimal): `serde`/`serde_json`, `lz4_flex`, `tar`, `blake3`, `windows` (known folders, process list, drives), `aes-gcm` + `argon2` (optional encryption), `thiserror`.
- winget invoked as a process only for installing tools (no Windows API alternative); everything else via the `windows` crate.
- `api.ts` wraps all invokes; types mirror Rust structs.
- Settings in the app data folder, atomic writes. Strict CSP, no remote content, opener limited to vsa.edu.in and the e-mail address.
- Status bar: live messages (left), `Vidyasagar Academy | v<version>` (right). Context menus on the tree and lists. Per-monitor DPI aware, SVG icons, multi-size .ico.
- Release: `build.bat` → `Release\ClaudeMigrationUtility_<ver>_Setup.exe` and `_Portable.exe`. Portable EXE is the main use case (run from USB on the new PC).

## 6. Milestones

| Ver | Deliverable |
|-----|-------------|
| 0.0.1 | Project scaffold, GitHub repo, README, NOTICE, privacy-policy.md, About box, status bar |
| 0.1.0 | Scanner: detect all items in section 2 on this PC, tree view with sizes |
| 0.2.0 | Backup engine: archive + manifest + hashes, progress/pause/cancel, verify |
| 0.3.0 | Restore engine: path remapping, rollback folder, undo, verify |
| 0.4.0 | Prerequisites: detect and install tools via winget |
| 0.5.0 | Optional encryption for credentials |
| 0.6.0 | Compare, logs, context menus, polish, DPI checks |
| 1.0.0 | Full test: backup on this PC → restore on a clean Windows VM → Claude Desktop and Claude Code work with all projects, skills and settings |

Each milestone: `cargo test` on real temp folders, clippy/fmt/tsc clean, run and check every screen.

## 7. Decisions needed from Professor
1. **App name:** ✅ Confirmed: "Claude Migration Utility".
2. **Credentials:** ✅ Confirmed: off by default; optional password-encrypted inclusion.
3. **Session history:** ✅ Confirmed: included by default.
4. **Project folders:** ✅ Confirmed: auto-detect from Claude Code history, plus manual add.
5. **GitHub repo name:** e.g. `dsvakola/claude-migration-utility`.
