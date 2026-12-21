import type { Connection } from "./ipc";

/** Where a connection goes: into a folder (null: Ungrouped), before another connection there or (null) at its end. */
export interface Place {
  folderId: string | null;
  beforeId: string | null;
}

/** The list after a move, as the backend will return it: only the order within each folder matters. */
export function moveInList(connections: Connection[], id: string, to: Place): Connection[] {
  const moved = connections.find((c) => c.id === id);
  if (!moved) return connections;
  const rest = connections.filter((c) => c.id !== id);
  const at = to.beforeId === null ? rest.length : rest.findIndex((c) => c.id === to.beforeId);
  if (at < 0) return connections;
  return [...rest.slice(0, at), { ...moved, folderId: to.folderId }, ...rest.slice(at)];
}

/** Whether a connection is already at a place, so that moving it there would change nothing. */
export function isAt(siblings: Connection[], id: string, to: Place): boolean {
  const at = siblings.findIndex((c) => c.id === id);
  return at >= 0 && (to.beforeId === id || to.beforeId === (siblings[at + 1]?.id ?? null));
}

/** One step up or down. Past the first or last connection of a folder it goes on into the folder shown above or below,
 * empty ones included. `groups` are the folders (null: Ungrouped) in the order their connections are shown.
 * Null at either end of the list. */
export function stepPlace(
  groups: (string | null)[],
  inGroup: (folderId: string | null) => Connection[],
  id: string,
  up: boolean,
): Place | null {
  const g = groups.findIndex((f) => inGroup(f).some((c) => c.id === id));
  const folderId = groups[g];
  if (folderId === undefined) return null;
  const siblings = inGroup(folderId);
  const at = siblings.findIndex((c) => c.id === id);
  if (up && at > 0) return { folderId, beforeId: siblings[at - 1]?.id ?? null };
  if (!up && at < siblings.length - 1) return { folderId, beforeId: siblings[at + 2]?.id ?? null };
  const next = groups[g + (up ? -1 : 1)];
  if (next === undefined) return null;
  return { folderId: next, beforeId: up ? null : (inGroup(next)[0]?.id ?? null) };
}
