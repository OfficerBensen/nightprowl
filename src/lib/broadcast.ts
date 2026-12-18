import { useSyncExternalStore } from "react";

/** Broadcast typing: terminals that have Broadcast on form one group, and what is typed into any of them goes to
 * every one of them that is connected. Kept in memory only; nothing is saved and typed text is never logged. */

let members: ReadonlySet<string> = new Set();
const senders = new Map<string, (data: string) => void>();
const listeners = new Set<() => void>();

function setMembers(next: Set<string>) {
  members = next;
  listeners.forEach((l) => l());
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** The ids of the terminals that are broadcasting. */
export function useBroadcast(): ReadonlySet<string> {
  return useSyncExternalStore(subscribe, () => members);
}

export function isBroadcasting(id: string): boolean {
  return members.has(id);
}

export function setBroadcasting(id: string, on: boolean) {
  if (members.has(id) === on) return;
  const next = new Set(members);
  if (on) next.add(id);
  else next.delete(id);
  setMembers(next);
}

export function stopBroadcasting() {
  if (members.size > 0) setMembers(new Set());
}

/** A terminal's way to send input to its own session (a no-op while it is not connected). Returns the unregister
 * function, which also takes the terminal out of the group. */
export function registerTerminal(id: string, send: (data: string) => void): () => void {
  senders.set(id, send);
  return () => {
    senders.delete(id);
    setBroadcasting(id, false);
  };
}

/** Sends input to every broadcasting terminal. */
export function broadcastInput(data: string) {
  for (const id of members) senders.get(id)?.(data);
}
