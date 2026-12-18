import { useEffect, useSyncExternalStore } from "react";
import { errorMessage, ipc, type Snippet, type SnippetInput } from "./ipc";

/** Saved command snippets, shared by every terminal and the Snippets dialog. Loaded once, then kept in step with
 * every save and delete made here. */
interface State {
  list: Snippet[] | null;
  error: string | null;
}

let state: State = { list: null, error: null };
let loading: Promise<void> | null = null;
const listeners = new Set<() => void>();

function set(next: State) {
  state = next;
  listeners.forEach((l) => l());
}

export function reloadSnippets(): Promise<void> {
  loading = ipc.listSnippets().then(
    (list) => set({ list, error: null }),
    (e: unknown) => set({ ...state, error: errorMessage(e) }),
  );
  return loading;
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function useSnippets(): State {
  const snapshot = useSyncExternalStore(subscribe, () => state);
  useEffect(() => {
    if (!loading) void reloadSnippets();
  }, []);
  return snapshot;
}

export async function saveSnippet(id: string | null, input: SnippetInput): Promise<Snippet> {
  const saved = await ipc.saveSnippet(id, input);
  await reloadSnippets();
  return saved;
}

export async function deleteSnippet(id: string): Promise<void> {
  await ipc.deleteSnippet(id);
  await reloadSnippets();
}

/** Case-insensitive match on the name or the command. */
export function filterSnippets(list: Snippet[], query: string): Snippet[] {
  const q = query.trim().toLowerCase();
  if (!q) return list;
  return list.filter((s) => s.name.toLowerCase().includes(q) || s.command.toLowerCase().includes(q));
}
