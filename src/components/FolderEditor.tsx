import { useState, type FormEvent } from "react";
import { errorMessage, ipc, type Folder } from "../lib/ipc";
import { ConfirmButton } from "./ConfirmButton";
import { folderOptions } from "./folders";

interface Props {
  /** null when creating a new folder. */
  folder: Folder | null;
  folders: Folder[];
  defaultParentId: string | null;
  onSaved: (f: Folder) => void;
  onDeleted: () => void;
  onNewSubfolder: (parentId: string) => void;
  onCancel: () => void;
}

export function FolderEditor(props: Props) {
  const { folder, folders } = props;
  const [name, setName] = useState(folder?.name ?? "");
  const [parentId, setParentId] = useState<string | null>(folder ? folder.parentId : props.defaultParentId);
  const [error, setError] = useState<string | null>(null);

  async function submit(e: FormEvent) {
    e.preventDefault();
    setError(null);
    try {
      const input = { name, parentId };
      props.onSaved(folder ? await ipc.updateFolder(folder.id, input) : await ipc.createFolder(input));
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  async function remove() {
    if (!folder) return;
    setError(null);
    try {
      await ipc.deleteFolder(folder.id);
      props.onDeleted();
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  return (
    <form className="editor" onSubmit={submit} autoComplete="off">
      <header className="editor-head">
        <h2>{folder ? `Folder: ${folder.name}` : "New folder"}</h2>
        {folder && (
          <div className="editor-actions">
            <button type="button" onClick={() => props.onNewSubfolder(folder.id)}>
              New subfolder
            </button>
            <ConfirmButton label="Delete" confirmLabel="Confirm delete" onConfirm={remove} />
          </div>
        )}
      </header>

      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}

      <div className="grid">
        <label>
          Name
          <input required maxLength={200} value={name} onChange={(e) => setName(e.target.value)} />
        </label>
        <label>
          Inside
          <select value={parentId ?? ""} onChange={(e) => setParentId(e.target.value || null)}>
            <option value="">(top level)</option>
            {folderOptions(folders, folder?.id).map(({ folder: f, label }) => (
              <option key={f.id} value={f.id}>
                {label}
              </option>
            ))}
          </select>
        </label>
        {folder && (
          <p className="hint span-2">Deleting a folder moves its connections and subfolders up one level.</p>
        )}
      </div>

      <footer className="editor-foot">
        <button type="button" onClick={props.onCancel}>
          Cancel
        </button>
        <button type="submit" className="primary">
          {folder ? "Save" : "Create"}
        </button>
      </footer>
    </form>
  );
}
