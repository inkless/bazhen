import type { HarnessId, StartPhase } from "@bazhen/protocol/web";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { Dialog } from "@bazhen/web-ui/Dialog.tsx";
import { SegmentedControl } from "@bazhen/web-ui/SegmentedControl.tsx";
import { type SubmitEvent, useEffect, useId, useRef, useState } from "react";
import { type Project, useProjects } from "../../shell/project.tsx";
import { navigateFromHere } from "../../shell/router.tsx";
import type { Starting } from "../../shell/Shell.tsx";
import { useToast } from "../../shell/toasts.tsx";
import {
  type AgentLaunch,
  mayHaveStarted,
  useDefaultName,
  useLaunchActions,
  useRoles,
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
import { type ProjectChoice, ProjectField } from "./ProjectField.tsx";
import "./start-agent.css";

const HARNESSES = (["claude-code", "codex"] as const satisfies readonly HarnessId[]).map((id) => ({
  id,
  label: harnessName(id),
}));

/** What a start waits on in each phase, for the harness of the name given. */
const WAITS_ON: Readonly<Record<StartPhase, (harness: string) => string>> = {
  installing: (harness) =>
    `${harness} is installing first. That happens once, and can take a few minutes.`,
};

/**
 * What a start on `harness` waits on now, if anything is worth saying. Its own agent isn't known
 * until it is answered, but every start on a harness waits on the same install.
 */
function waitOf(projects: readonly Project[], harness: HarnessId): string | null {
  const phase = projects
    .flatMap(({ agents }) => agents)
    .find((agent) => agent.harness === harness && agent.startPhase !== null)?.startPhase;
  return phase == null ? null : WAITS_ON[phase](harnessName(harness));
}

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
 * The field a refusal of `launch` is about, as near as the daemon's code tells: only a name taken
 * conflicts, and once the name is checked only the folder can be invalid. Or the role, if one is
 * asked for and has gone since the roles were read, so then it is said of the start as a whole.
 */
function aboutOf(error: unknown, launch: AgentLaunch): About {
  const { code } = refusalOf(error);
  if (code === "invalid_request") return launch.role === undefined ? "directory" : null;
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
  /** The project whose agents' folders alone are offered; undefined for Solo, which offers all. */
  readonly project: Project | undefined;
}

/** Offers the folders known; none is chosen for the person. */
function Recent({ isDisabled, picking, project }: RecentProps) {
  const id = useId();
  const live = useShells(SHELLS_SHOWN);
  const shells = (live.status === "loading" ? undefined : live.data?.shells) ?? [];
  const folders = recentFolders(
    project === undefined
      ? shells
      : shells.filter((shell) =>
          project.agents.some(({ id: agent }) => agent === shell.linkedAgentId),
        ),
  );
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

/** The choice of no project, whose id no project has. */
const SOLO: ProjectChoice = { id: "", name: "Solo", note: "No project: pick a directory" };

/** What may be chosen: Solo, then the projects, those that can't be started in off. */
const choicesOf = (projects: readonly Project[]): readonly ProjectChoice[] => [
  SOLO,
  ...projects
    // A launch can't give an empty name, so Solo is the choice for the agents of none.
    .filter(({ agents }) => agents[0]?.project !== "")
    .map((project) => {
      const { id, name, agents } = project;
      // Its whole name, which a start has to give, is read from an agent of it.
      if (agents.length === 0) {
        return {
          id,
          name,
          project,
          isOff: true,
          note: "No live agent, so none can be started in it",
        };
      }
      return {
        id,
        name,
        project,
        note: `${agents.length} agent${agents.length === 1 ? "" : "s"} running`,
      };
    }),
];

/** What is chosen: a project's whole name and folder once read, or why it can't be started in. */
interface Chosen {
  readonly choice: ProjectChoice;
  readonly status: "reading" | "ready" | "failed";
  readonly name?: string;
  /** Where it starts, if that is known and the person hasn't asked for another. */
  readonly folder?: string | undefined;
  readonly why?: string;
}

/** The project chosen, Solo at first, which is read as it is chosen. */
function useProjectChoice() {
  const actions = useLaunchActions();
  const [chosen, setChosen] = useState<Chosen>({ choice: SOLO, status: "ready" });
  const choose = (choice: ProjectChoice) => {
    if (choice.project === undefined) {
      setChosen({ choice, status: "ready" });
      return;
    }
    const reading: Chosen = { choice, status: "reading" };
    setChosen(reading);
    /** Settles this choice's read, unless another choice has been made since. */
    const land = (found: Omit<Chosen, "choice">) =>
      setChosen((now) => (now === reading ? { choice, ...found } : now));
    actions.projectOf(choice.project.agents.map(({ id }) => id)).then(
      ({ name, folder }) =>
        land(
          name === null
            ? { status: "failed", why: "Its name is too long to start an agent in." }
            : { status: "ready", name, folder: folder ?? undefined },
        ),
      (error: unknown) =>
        land({ status: "failed", why: `Couldn't read its name: ${failureOf(error)}` }),
    );
  };
  /** Lets the person give another folder than the project's. */
  const forgetFolder = () => setChosen((now) => ({ ...now, folder: undefined }));
  return { ...chosen, isSolo: chosen.choice.id === SOLO.id, choose, forgetFolder };
}

/** The choice of no role, which no role's key can be. */
const PLAIN = {
  key: "",
  title: "Plain",
  description: "No role. For a quick question or another repo.",
};

/** The role an agent of a project starts in unless the person picks another. */
const PROJECT_ROLE = "worker";

/** The role picked, or else the default: Plain for Solo, and Worker for a project. */
function useRoleChoice(isOpen: boolean, isSolo: boolean) {
  const read = useRoles(isOpen);
  const [picked, pick] = useState<string | null>(null);
  const roles = [...(read.status === "ready" ? read.roles : []), PLAIN];
  const key = picked ?? (isSolo ? PLAIN.key : PROJECT_ROLE);
  const role = roles.find((one) => one.key === key) ?? (read.status === "loading" ? null : PLAIN);
  const why = read.status === "failed" ? `Couldn't read the roles: ${failureOf(read.error)}` : null;
  return { roles, role, why, pick };
}

interface RoleFieldProps extends ReturnType<typeof useRoleChoice> {
  readonly id: string;
  readonly isDisabled: boolean;
}

/** Scrolls `list` alone, and no further than it takes to show its checked role whole. */
function showChecked(list: HTMLElement) {
  const row = list.querySelector(":checked")?.closest("label");
  if (row == null) return;
  const [shown, wanted] = [list.getBoundingClientRect(), row.getBoundingClientRect()];
  if (wanted.top < shown.top) list.scrollTop -= shown.top - wanted.top;
  else if (wanted.bottom > shown.bottom) list.scrollTop += wanted.bottom - shown.bottom;
}

/** The role list's ref, which keeps the role of `key` in view as it is chosen and as the list shrinks. */
function useCheckedInView(key: string | undefined) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const list = ref.current;
    if (list === null || key === undefined) return undefined;
    // It reports once as it starts, which shows the role just chosen.
    const observer = new ResizeObserver(() => showChecked(list));
    observer.observe(list);
    return () => observer.disconnect();
  }, [key]);
  return ref;
}

function RoleField({ id, roles, role, why, pick, isDisabled }: RoleFieldProps) {
  const list = useCheckedInView(role?.key);
  return (
    <>
      <fieldset className="start-agent-roles start-agent-group" disabled={isDisabled}>
        <legend>Role</legend>
        <div ref={list} className="start-agent-role-list">
          {roles.map(({ key, title, description }) => (
            <label key={key} className="start-agent-role">
              <input
                type="radio"
                name={id}
                value={key}
                checked={key === role?.key}
                onChange={() => pick(key)}
              />
              <span className="start-agent-role-title">{title}</span>{" "}
              <span className="start-agent-role-description">{description}</span>
            </label>
          ))}
        </div>
      </fieldset>
      <Problem id={`${id}-problem`} why={why} />
    </>
  );
}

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
  const { projects } = useProjects();
  const project = useProjectChoice();
  const cwd = project.folder ?? directory.trim();
  /** Whether Directory takes focus as it is drawn: not when it is back for another project. */
  const [takesFocus, setTakesFocus] = useState(true);
  const roleChoice = useRoleChoice(isOpen, project.isSolo);
  const { role } = roleChoice;
  const canStart =
    cwd !== "" && picking.reading === null && project.status === "ready" && role !== null;
  const defaultName = useDefaultName(isOpen && project.status === "ready" ? cwd : "", project.name);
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
    const asked = {
      harness,
      cwd,
      ...(project.name === undefined ? {} : { project: project.name }),
      ...(role.key === PLAIN.key ? {} : { role: role.key }),
    };
    if (name.trim() === "") {
      start(asked);
      return;
    }
    const checked = checkAgentName(name.trim());
    if ("problem" in checked) setNameProblem(checked.problem);
    else start({ ...asked, name: checked.name });
  };

  const summary = [
    name.trim() || defaultName,
    harnessName(harness),
    role?.title,
    cwd || "no directory yet",
  ];
  return (
    <Dialog
      title="Start an agent"
      width="wide"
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
          <div className="start-agent-foot">
            <p className="start-agent-summary">{summary.filter(Boolean).join(" · ")}</p>
            <p className="start-agent-wait" role="status">
              {pending ? waitOf(projects, harness) : null}
            </p>
          </div>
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
        <ProjectField
          choices={choicesOf(projects)}
          currentId={project.choice.id}
          label={project.isSolo ? "Solo · no project" : project.choice.name}
          describedBy={project.why === undefined ? undefined : `${id}-project`}
          isDisabled={pending}
          onChoose={(choice) => {
            setTakesFocus(false);
            picking.cancel();
            forgetRefusal();
            project.choose(choice);
          }}
        />
        <Problem id={`${id}-project`} why={project.why ?? null} />
        {project.folder === undefined ? (
          <>
            <label className="start-agent-field">
              <span className="start-agent-label">Directory</span>
              <input
                autoFocus={takesFocus}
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
            <Recent
              isDisabled={pending}
              picking={picking}
              project={
                projects.find((one) => one.id === project.choice.id) ?? project.choice.project
              }
            />
          </>
        ) : (
          <div className="start-agent-where">
            <p>
              Starts in <span className="start-agent-folder">{project.folder}</span>
            </p>
            <Button
              size="sm"
              aria-label="Change the directory"
              isDisabled={pending}
              onPress={() => {
                setDirectory(cwd);
                setTakesFocus(true);
                forgetRefusal();
                project.forgetFolder();
              }}
            >
              Change
            </Button>
          </div>
        )}
        <div className="start-agent-field start-agent-group">
          <span aria-hidden="true" className="start-agent-label">
            Harness
          </span>
          <SegmentedControl
            mode="radio"
            label="Harness"
            items={HARNESSES.map((item) => ({ ...item, isDisabled: pending }))}
            selected={harness}
            onSelect={setHarness}
          />
        </div>
        <RoleField {...roleChoice} id={`${id}-role`} isDisabled={pending} />
        <label className="start-agent-field start-agent-group">
          <span className="start-agent-label">Name</span>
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
