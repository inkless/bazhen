import { Button } from "@bazhen/web-ui/Button.tsx";
import { type Ref, useId } from "react";
import { useRecentFolders } from "../../subjects/folders.ts";
import "./start-agent.css";

/** The most folders offered. */
const MOST_RECENT = 3;

interface LastUsedProps {
  readonly isDisabled: boolean;
  readonly onPick: (folder: string) => void;
}

/**
 * Offers the first few folders last used, which are asked for only while this is drawn; none is
 * chosen for the person.
 */
export function LastUsed({ isDisabled, onPick }: LastUsedProps) {
  const id = useId();
  const live = useRecentFolders();
  const used = (live.status === "loading" ? undefined : live.data) ?? [];
  if (used.length === 0) return null;
  return (
    <div role="group" aria-labelledby={id} className="start-agent-recent">
      <span id={id}>Recent</span>
      {used.slice(0, MOST_RECENT).map(({ folder }) => (
        <Button key={folder} size="sm" isDisabled={isDisabled} onPress={() => onPick(folder)}>
          {folder}
        </Button>
      ))}
    </div>
  );
}

interface FolderFieldProps {
  /** The id of what is wrong with it, once something is. */
  readonly id: string;
  readonly label: string;
  readonly ref?: Ref<HTMLInputElement>;
  readonly value: string;
  readonly why: string | null;
  readonly isDisabled: boolean;
  readonly autoFocus?: boolean;
  /** Whether it stands apart from the field before it. */
  readonly startsGroup?: boolean;
  readonly onType: (folder: string) => void;
  readonly onLeave?: () => void;
  /** Takes one of the folders used last. */
  readonly onPick: (folder: string) => void;
}

/** Where the person types a folder, or picks one used last. */
export const FolderField = ({
  id,
  label,
  ref,
  value,
  why,
  isDisabled,
  autoFocus = false,
  startsGroup = false,
  onType,
  onLeave,
  onPick,
}: FolderFieldProps) => (
  <>
    <label className={`start-agent-field${startsGroup ? " start-agent-group" : ""}`}>
      <span className="start-agent-label">{label}</span>
      <input
        ref={ref}
        autoFocus={autoFocus}
        className="start-agent-path"
        value={value}
        placeholder="~/src/…"
        readOnly={isDisabled}
        aria-invalid={why !== null}
        aria-describedby={why === null ? undefined : id}
        autoCapitalize="off"
        autoCorrect="off"
        spellCheck={false}
        onChange={(event) => onType(event.target.value)}
        onBlur={onLeave}
      />
    </label>
    <Problem id={id} why={why} />
    <LastUsed isDisabled={isDisabled} onPick={onPick} />
  </>
);

/** Brings what was just drawn into view, as it may be past the end of a form that is full. */
export const showWhole = (element: HTMLElement | null) =>
  element?.scrollIntoView({ block: "nearest" });

interface ProblemProps {
  readonly id: string;
  readonly why: string | null;
  readonly ref?: Ref<HTMLParagraphElement>;
}

/** What is wrong with a field, or with the form; a field it is about is described by its `id`. */
export const Problem = ({ id, why, ref }: ProblemProps) =>
  why !== null && (
    <p ref={ref} id={id} className="start-agent-problem" role="alert">
      {why}
    </p>
  );
