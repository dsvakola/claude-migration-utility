<p align="center">
  <img src="app-icon.svg" width="96" alt="Claude Migration Utility icon" />
</p>

# Claude Migration Utility

A portable Windows application that backs up the complete Claude environment of one PC into a single file and restores it on a clean Windows 10/11 PC, so that Claude Desktop, Claude Code, your projects, skills, standing instructions and settings work exactly as before.

**Version:** 0.4.1 (scan, backup, restore, and installing missing programs)

## What it will move

| Item | Location |
|------|----------|
| Claude Code user folder (settings, CLAUDE.md, skills, agents, commands, plugins, hooks, session history) | `%USERPROFILE%\.claude\` |
| Claude Code global state (MCP servers, project trust) | `%USERPROFILE%\.claude.json` |
| Claude Desktop configuration and extensions | `%APPDATA%\Claude\` (or the Microsoft Store package folder) |
| Project folders and shared assets | Detected from history and by searching every local drive (copies and old backups are listed but left unticked), plus folders you add |
| Developer tools (Node.js, pnpm, Rust, Git, …) | Reinstalled on the new PC with winget |
| Git identity and selected environment variables | Optional |

Sign-in tokens and API keys are excluded by default. They can be included only in a password-encrypted backup.

## Restoring on a new PC

1. Install the utility on the new PC (or run the portable EXE) and copy the `.vsab` backup file there.
2. Click **Start restore…** and open the backup file. Under **Programs on this PC**, install what is missing (Claude Desktop, Claude Code, Node.js, Git …) with one click; winget downloads each program from its publisher.
3. Check **Where things go**: the old user folder maps to your user folder, and each old drive to the same drive (or to `C:\Drive X` when this PC has no such drive). Every place can be changed.
4. Tick what to restore, and the user variables to set (PATH entries are added, never removed). Click **Restore**: the backup file is checked completely before anything is written, and paths inside settings files and project history are updated to the new places.
5. Every file that already exists and differs is first copied to a restore record. **Undo this restore** (or **Earlier restores…** on the start page) puts everything back; nothing is deleted. Old records can be moved to the Recycle Bin there to free space.

## Roadmap

| Version | Feature |
|---------|---------|
| 0.0.1 | Project set-up, About box, status bar |
| 0.1.0 | Scanner with tree view and sizes |
| 0.1.1 | Project search on every local drive |
| 0.2.0 | Backup engine with verification |
| 0.3.0 | Restore with path mapping, rollback and undo |
| 0.4.0 | Prerequisite installer (winget) |
| 0.5.0 | Optional encryption for credentials |
| 0.6.0 | Compare, logs and polish |
| 1.0.0 | Fully tested release |

## Building from source

Requirements: Windows 10/11, [Rust](https://rustup.rs) (MSVC toolchain), Node.js with pnpm (via `corepack enable`), Microsoft C++ Build Tools and WebView2 (included in Windows 11).

```bat
pnpm install
pnpm tauri dev
```

To produce the release files, double-click `build.bat`. It creates:

- `Release\ClaudeMigrationUtility_<version>_Setup.exe` (installer)
- `Release\ClaudeMigrationUtility_<version>_Portable.exe` (portable, no installation needed)

## Technology

Tauri v2, Rust and TypeScript. Small download, low memory use, no bundled browser engine.

## Privacy

The application works entirely offline and sends no data anywhere. See [privacy-policy.md](privacy-policy.md).

## Developers

Developed by **Prof. Dattaraj S. Vidyasagar & Prof. Yash D. Vidyasagar**, for **Vidyasagar Academy**

- Website: https://vsa.edu.in/software/
- E-mail: softinquiry@vsa.edu.in

"Claude" is a trademark of Anthropic, PBC. This utility is an independent tool by Vidyasagar Academy and is not affiliated with or endorsed by Anthropic.

© 2026 Vidyasagar Academy. Licensed under the GNU GPL v3. See [NOTICE](NOTICE).
