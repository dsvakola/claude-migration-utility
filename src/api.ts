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
};
