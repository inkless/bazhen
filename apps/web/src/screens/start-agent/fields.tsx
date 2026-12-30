import { Button } from "@bazhen/web-ui/Button.tsx";
import { Select, type SelectChoice } from "@bazhen/web-ui/Select.tsx";
import { type Ref, useId } from "react";
import { useRecentFolders } from "../../subjects/folders.ts";
import { inTurn, wordedBy } from "../../subjects/place.ts";
import "./start-agent.css";

/** The most folders offered. */
const MOST_RECENT = 3;

interface LastUsedProps {
  readonly isDisabled: boolean;
  readonly onPick: (folder: string) => void;
}

/** Offers the first few folders last used; none is chosen for the person. */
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
  /** Given where it is checked as it is left: a line is then kept for what is wrong with it. */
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
    {onLeave === undefined ? <Problem id={id} why={why} /> : <KeptProblem id={id} why={why} />}
    <LastUsed isDisabled={isDisabled} onPick={onPick} />
  </>
);

/** The choice that names none, whose id no other has. */
const DEFAULT: SelectChoice = { id: "", label: "Default" };

/** A list with more than these is narrowed by typing. */
const MOST_LOOKED_THROUGH = 8;

/** Those whose name or id has what is typed as it stands, then those that have only its words. */
const findModels = (choices: readonly SelectChoice[], typed: string) => {
  const wanted = typed.trim().toLowerCase();
  const isWorded = wordedBy(typed);
  return inTurn(
    choices,
    ({ id, label }) => `${label}\n${id}`.toLowerCase().includes(wanted),
    ({ id, label }) => isWorded(label) || isWorded(id),
  );
};

const MODEL_FILTER = { label: "Filter models", find: findModels, none: "No model matches." };

interface OrDefaultProps {
  readonly label: string;
  readonly choices: readonly SelectChoice[];
  /** The id of the one chosen; null for Default, which leaves it to what is started. */
  readonly chosen: string | null;
  readonly onChoose: (id: string | null) => void;
  /** Whether more may come, so that a filter is there for them. */
  readonly isReading?: boolean;
  readonly describedBy?: string;
  readonly isDisabled: boolean;
  readonly ref?: Ref<HTMLButtonElement>;
}

/** What to start on, or how hard it thinks: one of a list, after Default. */
export const OrDefault = ({
  label,
  choices,
  chosen,
  onChoose,
  isReading = false,
  describedBy,
  isDisabled,
  ref,
}: OrDefaultProps) => (
  <Select
    label={label}
    showLabel
    choices={[DEFAULT, ...choices]}
    selected={chosen ?? DEFAULT.id}
    onSelect={({ id }) => onChoose(id === DEFAULT.id ? null : id)}
    filter={isReading || choices.length > MOST_LOOKED_THROUGH ? MODEL_FILTER : undefined}
    describedBy={describedBy}
    isDisabled={isDisabled}
    {...(ref === undefined ? {} : { ref })}
  />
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

/**
 * What is wrong with a field that is checked as it is left, with a line kept for it: a press is what
 * leaves the field, so its button must not move under it.
 */
export const KeptProblem = ({ id, why }: Pick<ProblemProps, "id" | "why">) => (
  <div className="start-agent-line">
    <Problem id={id} why={why} />
  </div>
);

interface SaidProps extends Pick<ProblemProps, "id" | "why"> {
  readonly hint: string;
}

/** What is wrong with the field above, or else what it is for, in the same place. */
export const Said = ({ id, why, hint }: SaidProps) =>
  why === null ? (
    <p id={id} className="start-agent-hint">
      {hint}
    </p>
  ) : (
    <Problem id={id} why={why} />
  );
