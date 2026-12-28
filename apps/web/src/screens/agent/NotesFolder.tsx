import { type Checked, Rename } from "../rename/Rename.tsx";

export type NotesFolderProps = {
  /** The folder, by its project and the path there; null for none. */
  folder: string | null;
  /** The one its preset names, which it has while none is set; null where that names none. */
  presetFolder: string | null;
  isEmpty: boolean;
  /** The agent's project; null for none. */
  project: string | null;
  /**
   * Sets the folder, null for its preset's or none. It gives null once set, or why it is refused.
   * Left out for an agent whose folder can't be set here.
   */
  onSet?: ((folder: string | null) => Promise<string | null>) | undefined;
};

/** What was typed is the daemon's to judge, as it alone knows the projects; empty is none. */
const checkFolder = (typed: string): Checked<string | null> => ({
  name: typed === "" ? null : typed,
});

/** What an empty field does, where it does anything. */
function emptied({ folder, presetFolder }: Pick<NotesFolderProps, "folder" | "presetFolder">) {
  if (presetFolder !== null) return ` Empty for its preset's, ${presetFolder}.`;
  return folder === null ? "" : " Empty for none.";
}

/** The folder of an agent's own notes, and its Set or Change. */
export function NotesFolder({ folder, presetFolder, isEmpty, project, onSet }: NotesFolderProps) {
  const said =
    folder === null ? (
      <span className="agent-none">No folder</span>
    ) : (
      <span>
        <span className="agent-cwd">{folder}</span>
        {isEmpty && <span className="agent-since">nothing in it yet</span>}
      </span>
    );
  if (onSet === undefined) return said;
  return (
    <Rename<string | null>
      name={folder ?? ""}
      label="Set the folder of its notes"
      verb={folder === null ? "Set" : "Change"}
      field="Folder"
      placeholder={project === null ? "notes/size" : `${project}/notes/size`}
      isLong
      check={checkFolder}
      note={`A project, then a folder in it. The agent is told, and no file is moved.${emptied({ folder, presetFolder })}`}
      onRename={onSet}
    >
      {said}
    </Rename>
  );
}
