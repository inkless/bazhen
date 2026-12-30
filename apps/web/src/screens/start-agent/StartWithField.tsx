import { Select } from "@bazhen/web-ui/Select.tsx";
import { useId } from "react";
import type { ReadLaunchers } from "../../subjects/launchers.ts";
import { RemoteTag } from "../../subjects/RemoteTag.tsx";
import { harnessName } from "../agent/agent.ts";
import { CommandOf, isFirstStart } from "../agent/LauncherWords.tsx";
import { failureOf } from "../needs-you/NeedRowView.tsx";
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
  const { command } = launcher;
  // The first time, its form shows the command beside the button that runs it.
  if (launcher.remote) {
    return isFirstStart(launcher) ? null : (
      <>
        {harnessName(harness)} on another computer, found by <CommandOf command={command} />.
      </>
    );
  }
  return (
    <>
      {harnessName(harness)}, started with <CommandOf command={command} />.
      {launcher.started === "changed" && " The launcher has changed since you last started it."}
    </>
  );
}

/** `one` as the list has it: a launcher with what it runs, or why it can't be used. */
const choiceOf = (one: StartWith, at: number) => ({
  id: one.id,
  label: one.name,
  ...(one.launcher?.remote === true ? { tag: <RemoteTag /> } : {}),
  note: one.launcher && harnessName(one.harness),
  problem: one.problem === null ? null : `Can't be used: ${one.problem}.`,
  // The launchers stand under a line.
  startsGroup: at === HARNESSES.length,
  startWith: one,
});

/** Which harness an agent starts with, or which launcher it starts through. */
export function StartWithField(props: StartWithFieldProps) {
  const { choices, startWith, read, isDisabled, onChoose } = props;
  const id = useId();
  const why =
    read.status === "failed"
      ? `Couldn't read the launchers: ${failureOf(read.error)}`
      : read.status === "ready" && read.problem !== null
        ? `The launchers in config.toml can't be used: ${read.problem}`
        : null;
  // The one picked is listed also once its launcher has gone, so the button says what it is.
  const isListed = choices.some((one) => one.id === startWith.id);
  const listed = isListed ? choices : [...choices, startWith];
  const says = choices.length > HARNESSES.length || startWith.problem !== null || why !== null;
  return (
    <div className="start-agent-field start-agent-group start-agent-with">
      <Select
        label="Start with"
        showLabel
        choices={listed.map(choiceOf)}
        selected={startWith.id}
        {...(says ? { describedBy: id } : {})}
        isDisabled={isDisabled}
        onSelect={(choice) => onChoose(choice.startWith)}
      />
      {says && (
        <div id={id}>
          <p className="start-agent-hint start-agent-kept" role="status">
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
