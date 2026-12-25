import { Button } from "@bazhen/web-ui/Button.tsx";
import { useId } from "react";
import { useRecentFolders } from "../../subjects/folders.ts";
import "./start-agent.css";

/** The most folders offered. */
const MOST_RECENT = 3;

interface FoldersProps {
  readonly isDisabled: boolean;
  readonly folders: readonly string[];
  readonly onPick: (folder: string) => void;
}

/** Offers the first few of `folders`; none is chosen for the person. */
export function Folders({ isDisabled, folders, onPick }: FoldersProps) {
  const id = useId();
  if (folders.length === 0) return null;
  return (
    <div role="group" aria-labelledby={id} className="start-agent-recent">
      <span id={id}>Recent</span>
      {folders.slice(0, MOST_RECENT).map((folder) => (
        <Button key={folder} size="sm" isDisabled={isDisabled} onPress={() => onPick(folder)}>
          {folder}
        </Button>
      ))}
    </div>
  );
}

/** Offers the folders last used, which are asked for only while this is drawn. */
export function LastUsed(props: Omit<FoldersProps, "folders">) {
  const live = useRecentFolders();
  const used = (live.status === "loading" ? undefined : live.data) ?? [];
  return <Folders {...props} folders={used.map(({ folder }) => folder)} />;
}

/** What is wrong with a field, or with the form; a field it is about is described by its `id`. */
export const Problem = ({ id, why }: { id: string; why: string | null }) =>
  why !== null && (
    <p id={id} className="start-agent-problem" role="alert">
      {why}
    </p>
  );
