// Typed wrappers for every backend command. The UI never calls invoke() directly.
import { Channel, invoke } from "@tauri-apps/api/core";

/** Mirrors `app_info::AppInfo` in Rust. */
export interface AppInfo {
  name: string;
  version: string;
  organization: string;
  developers: string;
  website: string;
  email: string;
  copyright: string;
}

/** Mirrors `scanner::rules::Advice`. */
export type Advice = "include" | "optional" | "exclude" | "credential";

/** Mirrors `scanner::ItemKind`. */
export type ItemKind = "file" | "folder" | "tool" | "variable";

/** Mirrors `scanner::ScanItem`. */
export interface ScanItem {
  id: string;
  label: string;
  path: string;
  kind: ItemKind;
  advice: Advice;
  selected: boolean;
  locked: boolean;
  note: string;
  sizeBytes: number;
  fileCount: number;
  excludedBytes: number;
  excludedCount: number;
  excludedNames: string[];
  unreadable: number;
  missing: boolean;
  userAdded: boolean;
  children: ScanItem[];
  /** For a duplicate project folder: the id of the main copy. */
  copyOf: string | null;
}

/** Mirrors `scanner::ScanGroup`. */
export interface ScanGroup {
  id: string;
  label: string;
  description: string;
  items: ScanItem[];
}

/** Mirrors `scanner::ScanReport`. */
export interface ScanReport {
  computerName: string;
  userName: string;
  home: string;
  scannedAtMs: number;
  durationMs: number;
  groups: ScanGroup[];
}

/** Mirrors `scanner::ScanProgress`. */
export interface ScanProgress {
  step: number;
  totalSteps: number;
  phase: string;
  path: string;
  files: number;
  bytes: number;
}

/** Mirrors `settings::AppSettings`. */
export interface AppSettings {
  extraPaths: string[];
}

/** Mirrors `backup::control::Phase`. */
export type BackupPhase = "preparing" | "writing" | "verifying";

/** Mirrors `backup::control::BackupProgress`. */
export interface BackupProgress {
  phase: BackupPhase;
  filesDone: number;
  filesTotal: number;
  bytesDone: number;
  bytesTotal: number;
  current: string;
}

/** Mirrors `backup::format::Skipped`. */
export interface Skipped {
  path: string;
  reason: string;
}

/** Mirrors `backup::format::SourceInfo`. */
export interface SourceInfo {
  index: number;
  id: string;
  group: string;
  label: string;
  path: string;
  kind: "file" | "folder";
  skipRebuildable: boolean;
  files: number;
  bytes: number;
}

/** Mirrors `backup::format::Header` (the description inside a backup file). */
export interface BackupHeader {
  format: number;
  appVersion: string;
  createdMs: number;
  createdLocal: string;
  computerName: string;
  userName: string;
  home: string;
  sources: SourceInfo[];
  tools: { id: string; name: string; note: string; path: string }[];
  environment: { name: string; value: string }[];
  plannedFiles: number;
  plannedBytes: number;
}

/** Mirrors `backup::verify::VerifyReport`. */
export interface VerifyReport {
  ok: boolean;
  files: number;
  bytes: number;
  problems: string[];
  header: BackupHeader | null;
  skippedWhenMade: number;
  incompleteWhenMade: number;
}

/** Mirrors `backup::BackupReport`. */
export interface BackupReport {
  path: string;
  replacedAs: string | null;
  files: number;
  bytes: number;
  archiveBytes: number;
  skipped: Skipped[];
  skippedCount: number;
  incomplete: string[];
  durationMs: number;
  verify: VerifyReport | null;
}

/** Mirrors `restore::mapping::Rule`. */
export interface Rule {
  from: string;
  to: string;
}

/** Mirrors `restore::RuleSuggestion`. */
export interface RuleSuggestion extends Rule {
  kind: "profile" | "drive";
  missing: boolean;
}

/** Mirrors `restore::SourcePlan`. */
export interface SourcePlan {
  index: number;
  label: string;
  group: string;
  kind: "file" | "folder";
  from: string;
  to: string;
  files: number;
  bytes: number;
  exists: boolean;
  problem: string;
}

/** Mirrors `restore::RestorePlan`. */
export interface RestorePlan {
  header: BackupHeader;
  sources: SourcePlan[];
  newHome: string;
  free: { drive: string; free: number }[];
  sizesKnown: boolean;
}

/** Mirrors `restore::SpaceIssue`. */
export interface SpaceIssue {
  drive: string;
  needed: number;
  free: number;
  estimated: boolean;
  message: string;
}

/** Mirrors `RestoreSetup` in lib.rs. */
export interface RestoreSetup {
  plan: RestorePlan;
  rules: RuleSuggestion[];
  running: string[];
}

/** Mirrors `restore::RestoreOptions`. */
export interface RestoreOptions {
  sources: number[];
  rules: Rule[];
  updatePaths: boolean;
  /** Names of the user variables to set. */
  environment: string[];
}

/** Mirrors `restore::RestoreReport`. */
export interface RestoreReport {
  written: number;
  unchanged: number;
  replaced: number;
  bytes: number;
  pathsUpdated: string[];
  historyRenamed: number;
  problems: string[];
  cancelled: boolean;
  verified: number;
  variables: string[];
  journalDir: string;
  durationMs: number;
}

/** Mirrors `restore::journal::JournalSummary`. */
export interface RestoreRecord {
  id: string;
  dir: string;
  backup: string;
  createdLocal: string;
  sourceComputer: string;
  files: number;
  replaced: number;
  variables: number;
  bytes: number;
  finished: boolean;
  undone: boolean;
}

/** Mirrors `restore::journal::UndoReport`. */
export interface UndoReport {
  putBack: number;
  movedAside: number;
  foldersRemoved: number;
  variablesRestored: number;
  undoneDir: string;
  problems: string[];
}

/** Mirrors `prereq::Prerequisite`. */
export interface Prerequisite {
  id: string;
  name: string;
  oldVersion: string | null;
  installed: boolean;
  version: string | null;
  package: string;
}

/** Mirrors `prereq::InstallReport`. */
export interface InstallReport {
  ok: boolean;
  already: boolean;
  restartNeeded: boolean;
  code: number;
  message: string;
  output: string[];
}

/** Mirrors `restore::env::EnvPlan`. */
export interface EnvPlan {
  name: string;
  backupValue: string;
  newValue: string;
  current: string | null;
  same: boolean;
  isPath: boolean;
  added: string[];
}

/** Commands reject with a user-readable message (Rust `AppError`). */
export type AppError = string;

export function errorMessage(e: unknown): string {
  if (typeof e === "string") return e;
  if (e instanceof Error) return e.message;
  return "An unexpected error occurred.";
}

export const api = {
  getAppInfo: (): Promise<AppInfo> => invoke<AppInfo>("get_app_info"),
  openWebsite: (): Promise<void> => invoke<void>("open_website"),
  openEmail: (): Promise<void> => invoke<void>("open_email"),

  scanEnvironment: (onProgress: (p: ScanProgress) => void): Promise<ScanReport> => {
    const channel = new Channel<ScanProgress>();
    channel.onmessage = onProgress;
    return invoke<ScanReport>("scan_environment", { onProgress: channel });
  },
  cancelScan: (): Promise<void> => invoke<void>("cancel_scan"),

  getSettings: (): Promise<AppSettings> => invoke<AppSettings>("get_settings"),
  addExtraPaths: (folders: boolean): Promise<AppSettings | null> =>
    invoke<AppSettings | null>("add_extra_paths", { folders }),
  removeExtraPath: (path: string): Promise<AppSettings> =>
    invoke<AppSettings>("remove_extra_path", { path }),
  revealPath: (path: string): Promise<void> => invoke<void>("reveal_path", { path }),

  chooseBackupFile: (): Promise<string | null> => invoke<string | null>("choose_backup_file"),
  chooseBackupToOpen: (): Promise<string | null> => invoke<string | null>("choose_backup_to_open"),
  createBackup: (ids: string[], destination: string, onProgress: (p: BackupProgress) => void): Promise<BackupReport> => {
    const channel = new Channel<BackupProgress>();
    channel.onmessage = onProgress;
    return invoke<BackupReport>("create_backup", { ids, destination, onProgress: channel });
  },
  verifyBackup: (path: string, onProgress: (p: BackupProgress) => void): Promise<VerifyReport> => {
    const channel = new Channel<BackupProgress>();
    channel.onmessage = onProgress;
    return invoke<VerifyReport>("verify_backup", { path, onProgress: channel });
  },
  readBackupInfo: (path: string): Promise<BackupHeader> => invoke<BackupHeader>("read_backup_info", { path }),
  pauseBackup: (paused: boolean): Promise<void> => invoke<void>("pause_backup", { paused }),
  cancelBackup: (): Promise<void> => invoke<void>("cancel_backup"),

  chooseFolder: (start: string | null): Promise<string | null> => invoke<string | null>("choose_folder", { start }),
  prepareRestore: (path: string): Promise<RestoreSetup> => invoke<RestoreSetup>("prepare_restore", { path }),
  previewRestore: (path: string, rules: Rule[]): Promise<RestorePlan> =>
    invoke<RestorePlan>("preview_restore", { path, rules }),
  runningClaude: (): Promise<string[]> => invoke<string[]>("running_claude"),
  startRestore: (path: string, options: RestoreOptions, onProgress: (p: BackupProgress) => void): Promise<RestoreReport> => {
    const channel = new Channel<BackupProgress>();
    channel.onmessage = onProgress;
    return invoke<RestoreReport>("start_restore", { path, options, onProgress: channel });
  },
  checkPrerequisites: (path: string): Promise<Prerequisite[]> => invoke<Prerequisite[]>("check_prerequisites", { path }),
  installPrerequisite: (id: string, oldVersion: string | null, onOutput: (line: string) => void): Promise<InstallReport> => {
    const channel = new Channel<string>();
    channel.onmessage = onOutput;
    return invoke<InstallReport>("install_prerequisite", { id, oldVersion, onOutput: channel });
  },
  planEnvironment: (path: string, rules: Rule[]): Promise<EnvPlan[]> => invoke<EnvPlan[]>("plan_environment", { path, rules }),
  checkSpace: (path: string, rules: Rule[], sources: number[]): Promise<SpaceIssue[]> =>
    invoke<SpaceIssue[]>("check_space", { path, rules, sources }),
  removeRestoreRecord: (id: string): Promise<void> => invoke<void>("remove_restore_record", { id }),
  listRestores: (): Promise<RestoreRecord[]> => invoke<RestoreRecord[]>("list_restores"),
  undoRestore: (id: string): Promise<UndoReport> => invoke<UndoReport>("undo_restore", { id }),
};
