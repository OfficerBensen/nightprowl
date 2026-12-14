import { invoke } from "@tauri-apps/api/core";

/** Mirrors `AppError` in src-tauri/src/error.rs (serialized as `{ kind, message }`). */
export interface AppError {
  kind: string;
  message: string;
}

export function isAppError(e: unknown): e is AppError {
  return typeof e === "object" && e !== null && "kind" in e && "message" in e;
}

export interface AppInfo {
  name: string;
  version: string;
}

export const ipc = {
  appInfo: () => invoke<AppInfo>("app_info"),
};
