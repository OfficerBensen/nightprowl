import { useSyncExternalStore } from "react";
import type { ConflictRequest, TransferProgress, TransferStatus } from "./ipc";

/** One upload or download, as a Files panel tracks it. */
export interface TransferItem {
  id: string;
  label: string;
  /** True while the native picker is open; not shown yet. */
  pending: boolean;
  status: TransferStatus;
  progress: TransferProgress | null;
  conflict: ConflictRequest | null;
}

export const ENDED = new Set<TransferStatus["state"]>(["done", "cancelled", "error"]);

/** The transfers of one Files panel (one session tab), shown in the window's Transfers bar. */
export interface TransferGroup {
  owner: string;
  /** The session's connection name. */
  session: string;
  items: TransferItem[];
  cancel: (id: string) => void;
  clearFinished: () => void;
}

// Each Files panel owns its transfers (listeners, cancel on close); it publishes them here
// so the Transfers bar can list every session's transfers in one place.
const groups = new Map<string, TransferGroup>();
let snapshot: TransferGroup[] = [];
const listeners = new Set<() => void>();

export function publishTransfers(owner: string, group: TransferGroup | null) {
  if (group && group.items.length > 0) groups.set(owner, group);
  else if (!groups.delete(owner)) return;
  snapshot = [...groups.values()];
  listeners.forEach((l) => l());
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function useTransferGroups(): TransferGroup[] {
  return useSyncExternalStore(subscribe, () => snapshot);
}
