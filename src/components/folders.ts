import type { Folder } from "../lib/ipc";

/** Folders in tree order with "Parent / Child" labels, for <select> lists. */
export function folderOptions(folders: Folder[], exclude?: string): { folder: Folder; label: string }[] {
  const ids = new Set(folders.map((f) => f.id));
  const out: { folder: Folder; label: string }[] = [];
  const walk = (parent: string | null, prefix: string) => {
    for (const f of folders) {
      const p = f.parentId && ids.has(f.parentId) ? f.parentId : null;
      if (p !== parent || f.id === exclude) continue;
      const label = prefix ? `${prefix} / ${f.name}` : f.name;
      out.push({ folder: f, label });
      walk(f.id, label);
    }
  };
  walk(null, "");
  return out;
}
