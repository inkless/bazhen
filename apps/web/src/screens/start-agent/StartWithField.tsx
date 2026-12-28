import { useId } from "react";
import type { ReadLaunchers } from "../../subjects/launchers.ts";
import { RemoteTag } from "../../subjects/RemoteTag.tsx";
import { harnessName } from "../agent/agent.ts";
import { CommandOf, isFirstStart } from "../agent/LauncherWords.tsx";
import { failureOf } from "../needs-you/NeedRowView.tsx";
import { stepRows } from "../row-keys.ts";
import { PickField, usePick } from "./PickField.tsx";
import { HARNESSES, type StartWith } from "./start-with.ts";

export interface StartWithFieldProps {
  /** The harnesses, then the person's launchers. */
  readonly choices: readonly StartWith[];
  readonly startWith: StartWith;
  readonly read: ReadLaunchers;
  readonly isDisabled: boolean;
  readonly onChoose: (startWith: StartWith) => void;
}

/** What a start through a launcher runs, and whether that changed since a person last started it. */
function LauncherHint({ startWith: { harness, launcher, problem } }: { startWith: StartWith }) {
  if (launcher === null || problem !== null) return null;
  // The first time, its form shows the command beside the button that runs it.
  if (launcher.remote) {
    return isFirstStart(launcher) ? null : (
      <>
        {harnessName(harness)} on another computer, found by <CommandOf launcher={launcher} />.
      </>
    );
  }
  return (
    <>
      {harnessName(harness)}, started with <CommandOf launcher={launcher} />.
      {launcher.started === "changed" && " The launcher has changed since you last started it."}
    </>
  );
}

/** What stands beside a choice's name: why it can't be used, or else what a launcher runs. */
const noteOf = ({ harness, launcher, problem }: StartWith): string | null =>
  problem === null ? launcher && harnessName(harness) : `Can't be used: ${problem}.`;

/** Which harness an agent starts with, or which launcher it starts through. */
export function StartWithField(props: StartWithFieldProps) {
  const { choices, startWith, read, isDisabled, onChoose } = props;
  const id = useId();
  const pick = usePick();
  const why =
    read.status === "failed"
      ? `Couldn't read the launchers: ${failureOf(read.error)}`
      : read.status === "ready" && read.problem !== null
        ? `The launchers in config.toml can't be used: ${read.problem}`
        : null;
  const says = choices.length > HARNESSES.length || startWith.problem !== null || why !== null;
  return (
    <div className="start-agent-field start-agent-group start-agent-pick start-agent-with">
      <PickField
        label="Start with"
        chosen={
          <>
            {startWith.name}
            {startWith.launcher?.remote === true && (
              <>
                {" "}
                <RemoteTag />
              </>
            )}
          </>
        }
        {...(says ? { describedBy: id } : {})}
        isDisabled={isDisabled}
        pick={pick}
      >
        <StartWithList
          choices={choices}
          startWith={startWith}
          onChoose={(choice) => {
            pick.close();
            onChoose(choice);
          }}
        />
      </PickField>
      {says && (
        <div id={id}>
          <p className="start-agent-hint" role="status">
            <LauncherHint startWith={startWith} />
          </p>
          {startWith.problem !== null && (
            <p className="start-agent-hint">
              {startWith.name} can't be used: {startWith.problem}.
            </p>
          )}
          {why !== null && <p className="start-agent-hint">{why}</p>}
        </div>
      )}
    </div>
  );
}

/** The harnesses, a line, and the launchers under it. It opens with focus on what is chosen. */
function StartWithList({
  choices,
  startWith,
  onChoose,
}: Pick<StartWithFieldProps, "choices" | "startWith" | "onChoose">) {
  const focused = choices.find(({ id }) => id === startWith.id) ?? choices[0];
  return (
    <ul onKeyDown={(event) => stepRows(event, "li > button")}>
      {choices.map((choice, at) => {
        const note = noteOf(choice);
        return (
          <li key={choice.id} className={at === HARNESSES.length ? "start-agent-under-line" : ""}>
            {/* Not disabled, so that the keys and a screen reader reach why it can't be used. */}
            <button
              type="button"
              className="picks"
              autoFocus={choice === focused}
              aria-current={choice.id === startWith.id ? "true" : undefined}
              aria-disabled={choice.problem !== null}
              onClick={() => {
                if (choice.problem === null) onChoose(choice);
              }}
            >
              <span className="start-agent-choice">{choice.name}</span>{" "}
              {choice.launcher?.remote === true && (
                <>
                  <RemoteTag />{" "}
                </>
              )}
              {note !== null && <span className="start-agent-choice-note">{note}</span>}
            </button>
          </li>
        );
      })}
    </ul>
  );
}
