// Typed wrappers for every backend command. The UI never calls invoke() directly.
import { invoke } from "@tauri-apps/api/core";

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
};
