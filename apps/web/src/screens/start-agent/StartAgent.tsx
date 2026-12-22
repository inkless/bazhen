import type { HarnessId } from "@bazhen/protocol/web";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { Dialog } from "@bazhen/web-ui/Dialog.tsx";
import { SegmentedControl } from "@bazhen/web-ui/SegmentedControl.tsx";
import { type SubmitEvent, useId, useRef, useState } from "react";
import { navigateFromHere } from "../../shell/router.tsx";
import type { Starting } from "../../shell/Shell.tsx";
import { useToast } from "../../shell/toasts.tsx";
import {
  type AgentLaunch,
  mayHaveStarted,
  useDefaultName,
  useLaunchActions,
} from "../../subjects/launch.ts";
import { refusalOf } from "../../subjects/refusal.ts";
import {
  SHELLS_SHOWN,
  type ShellListRow,
  useShellActions,
  useShells,
} from "../../subjects/shells.ts";
import { harnessName } from "../agent/agent.ts";
import { checkAgentName } from "../agent/RenameAgent.tsx";
import { failureOf } from "../needs-you/NeedRowView.tsx";
import "./start-agent.css";

const HARNESSES = (["claude-code", "codex"] as const satisfies readonly HarnessId[]).map((id) => ({
  id,
  label: harnessName(id),
}));

/** The dialog that starts an agent. Each opening starts from an empty form. */
export function StartAgent({ isOpen, onOpenChange, onStarted }: Starting) {
  const [opening, setOpening] = useState({ isOpen, count: 0 });
  if (opening.isOpen !== isOpen) {
    setOpening({ isOpen, count: opening.count + (isOpen ? 1 : 0) });
  }
  return (
    <StartForm
      key={opening.count}
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      onStarted={onStarted}
    />
  );
}

/** The field a refusal is about; null for one about the start as a whole. */
type About = "directory" | "name" | null;

/** Why a launch was refused, and what that is about. */
interface Refused {
  readonly why: string;
  readonly about: About;
}

/**
 * The field a refusal of `launch` is about, which the daemon's code tells: of what this form sends,
 * only the folder can be invalid once the name is checked, and only a name taken conflicts.
 */
function aboutOf(error: unknown, launch: AgentLaunch): About {
  const { code } = refusalOf(error);
  if (code === "invalid_request") return "directory";
  return code === "conflict" && launch.name !== undefined ? "name" : null;
}

/** Asks for the launch, one at a time, and opens the new agent's page. */
function useStart(onStarted: Starting["onStarted"]) {
  const actions = useLaunchActions();
  const { show } = useToast();
  const [pending, setPending] = useState(false);
  const [refused, setRefused] = useState<Refused | null>(null);
  /** The launch that may have started its agent, and its key, for a try again to give again. */
  const unsettled = useRef<{ asked: string; key: string } | null>(null);
  /** Says the agent of `id` started, by the name asked for, or else by the one it was given. */
  const announce = async (id: string, asked: string | undefined) => {
    const name = asked ?? (await actions.nameOf(id).catch(() => "an agent"));
    show(`Started ${name}.`);
  };
  const start = (launch: AgentLaunch) => {
    if (pending) return;
    setPending(true);
    setRefused(null);
    const go = navigateFromHere();
    const asked = JSON.stringify(launch);
    const key = unsettled.current?.asked === asked ? unsettled.current.key : actions.newKey();
    unsettled.current = { asked, key };
    actions.launch(launch, key).then(
      (id) => {
        onStarted(() => go({ name: "agent", id }));
        void announce(id, launch.name);
      },
      (error: unknown) => {
        if (!mayHaveStarted(error)) unsettled.current = null;
        setRefused({ why: failureOf(error), about: aboutOf(error, launch) });
        setPending(false);
      },
    );
  };
  return { start, pending, refused, forgetRefusal: () => setRefused(null) };
}

/** The most folders offered. */
const MOST_RECENT = 3;

/** The bytes of a listed folder past which the list may have cut it, at 200, and not said so. */
const WHOLE_BYTES = 150;

const mayBeCut = (cwd: string) =>
  new TextEncoder().encode(JSON.stringify(cwd)).length > WHOLE_BYTES;

/**
 * A shell in each folder shells are open in, agents' among them, the last opened first. Two that
 * may be cut are both given, as they may be two folders.
 */
function recentFolders(shells: readonly ShellListRow[]): ShellListRow[] {
  const newest = shells.toSorted((a, b) => (b.openedAt ?? "").localeCompare(a.openedAt ?? ""));
  const first = newest.filter(
    ({ cwd }, i) => mayBeCut(cwd) || newest.findIndex((s) => s.cwd === cwd) === i,
  );
  return first.slice(0, MOST_RECENT);
}

/**
 * Reads the folder of the shell pressed, whole, and gives it to `onPick`. One read counts at a
 * time: a newer press, or `cancel`, drops the one before, however late it answers.
 */
function useFolderPick(onPick: (cwd: string) => void) {
  const actions = useShellActions();
  const turn = useRef(0);
  const [reading, setReading] = useState<string | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const begin = (shell: string | null) => {
    turn.current += 1;
    setReading(shell);
    setFailed(null);
    return turn.current;
  };
  // Never the row's folder: a list may cut it, which would name another folder.
  const pick = (shell: ShellListRow) => {
    const mine = begin(shell.id);
    const land = (then: () => void) => {
      if (turn.current !== mine) return;
      setReading(null);
      then();
    };
    actions.read(shell.id).then(
      ({ cwd }) => land(() => onPick(cwd)),
      (error: unknown) =>
        land(() => setFailed(`Couldn't read the folder of ${shell.label}: ${failureOf(error)}`)),
    );
  };
  return { pick, reading, failed, cancel: () => void begin(null) };
}

interface RecentProps {
  readonly isDisabled: boolean;
  readonly picking: ReturnType<typeof useFolderPick>;
}

/** Offers the folders known; none is chosen for the person. */
function Recent({ isDisabled, picking }: RecentProps) {
  const id = useId();
  const live = useShells(SHELLS_SHOWN);
  const folders = live.status === "loading" ? [] : recentFolders(live.data?.shells ?? []);
  return (
    <>
      {folders.length > 0 && (
        <div role="group" aria-labelledby={id} className="start-agent-recent">
          <span id={id}>Recent</span>
          {folders.map((shell) => (
            <Button
              key={shell.id}
              size="sm"
              isDisabled={isDisabled}
              isPending={picking.reading === shell.id}
              onPress={() => picking.pick(shell)}
            >
              {shell.cwd}
            </Button>
          ))}
        </div>
      )}
      <Problem id={`${id}-failed`} why={picking.failed} />
    </>
  );
}

/** What is wrong with a field, or with the start; a field it is about is described by its `id`. */
const Problem = ({ id, why }: { id: string; why: string | null }) =>
  why !== null && (
    <p id={id} className="start-agent-problem" role="alert">
      {why}
    </p>
  );

function StartForm({ isOpen, onOpenChange, onStarted }: Starting) {
  const [directory, setDirectory] = useState("");
  const [harness, setHarness] = useState<HarnessId>("claude-code");
  const [name, setName] = useState("");
  const [nameProblem, setNameProblem] = useState<string | null>(null);
  const { start, pending, refused, forgetRefusal } = useStart(onStarted);
  const picking = useFolderPick((picked) => {
    setDirectory(picked);
    forgetRefusal();
  });
  const cwd = directory.trim();
  const canStart = cwd !== "" && picking.reading === null;
  const defaultName = useDefaultName(isOpen ? cwd : "");
  const id = useId();
  const refusalFor = (about: About) =>
    refused !== null && refused.about === about ? refused.why : null;
  const directoryProblem = refusalFor("directory");
  const nameWrong = nameProblem ?? refusalFor("name");
  /** Marks a field wrong for `why`, and has the words read out with it. */
  const wrong = (field: string, why: string | null) => ({
    "aria-invalid": why !== null,
    "aria-describedby": why === null ? undefined : `${id}-${field}`,
  });

  const submit = (event: SubmitEvent) => {
    event.preventDefault();
    if (!canStart) return;
    if (name.trim() === "") {
      start({ harness, cwd });
      return;
    }
    const checked = checkAgentName(name.trim());
    if ("problem" in checked) setNameProblem(checked.problem);
    else start({ harness, cwd, name: checked.name });
  };

  const summary = [name.trim() || defaultName, harnessName(harness), cwd || "no directory yet"];
  return (
    <Dialog
      title="Start an agent"
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      isDismissable={!pending}
      headAction={
        <Button isDisabled={pending} onPress={() => onOpenChange(false)}>
          Cancel
        </Button>
      }
      actions={
        <>
          <p className="start-agent-summary">{summary.filter(Boolean).join(" · ")}</p>
          <Button
            type="submit"
            form={`${id}-form`}
            variant="attention"
            isPending={pending}
            isDisabled={!canStart}
          >
            Start
          </Button>
        </>
      }
    >
      <form id={`${id}-form`} className="start-agent" onSubmit={submit} onChange={forgetRefusal}>
        <label className="start-agent-field">
          Directory
          <input
            autoFocus
            className="start-agent-path"
            value={directory}
            placeholder="~/src/…"
            readOnly={pending}
            {...wrong("directory", directoryProblem)}
            autoCapitalize="off"
            autoCorrect="off"
            spellCheck={false}
            onChange={(event) => {
              setDirectory(event.target.value);
              picking.cancel();
            }}
          />
        </label>
        <Problem id={`${id}-directory`} why={directoryProblem} />
        <Recent isDisabled={pending} picking={picking} />
        <div className="start-agent-field">
          <span aria-hidden="true">Harness</span>
          <SegmentedControl
            mode="radio"
            label="Harness"
            items={HARNESSES.map((item) => ({ ...item, isDisabled: pending }))}
            selected={harness}
            onSelect={setHarness}
          />
        </div>
        <label className="start-agent-field">
          Name
          <input
            value={name}
            placeholder={defaultName ?? "Chosen for you"}
            readOnly={pending}
            {...wrong("name", nameWrong)}
            autoCapitalize="off"
            autoCorrect="off"
            spellCheck={false}
            onChange={(event) => {
              setName(event.target.value);
              setNameProblem(null);
            }}
          />
        </label>
        <Problem id={`${id}-name`} why={nameWrong} />
        <Problem id={`${id}-start`} why={refusalFor(null)} />
      </form>
    </Dialog>
  );
}
