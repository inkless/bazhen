import type {
  HarnessId,
  HarnessModel,
  NameOrNone,
  PermissionMode,
  RoleDefinition,
  StartPhase,
} from "@bazhen/protocol/web";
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
import { type ModelLists, useModelLists } from "../../subjects/models.ts";
import type { Conversation } from "../../subjects/conversations.ts";
import { useRecentFolders } from "../../subjects/folders.ts";
import { refusalOf } from "../../subjects/refusal.ts";
import { useLastRoom } from "../../terminal/last-room.ts";
import { harnessName } from "../agent/agent.ts";
import { checkAgentName } from "../agent/RenameAgent.tsx";
import { failureOf } from "../needs-you/NeedRowView.tsx";
import { modelLabel } from "./ModelField.tsx";
import { modeName, MoreField } from "./MoreField.tsx";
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

/** Says that `picked` is dropped, as `harness` lacks it: Default may ask less than it did. */
function droppedMode(harness: HarnessId, picked: PermissionMode | null): string | null {
  if (picked === null || modeName(harness, picked)) return null;
  const other = HARNESSES.find(({ id }) => modeName(id, picked));
  const words = other && modeName(other.id, picked);
  return `${harnessName(harness)} has no “${words}”, so its permissions are Default.`;
}

/** Says that the model picked for `of` is dropped, as `harness` has models of its own. */
const droppedModel = (harness: HarnessId, picked: PickedModel | null, models: ModelLists) =>
  picked === null || picked.of === harness
    ? null
    : `${modelLabel(picked.model, models.of(picked.of))} is ${harnessName(picked.of)}'s, so the model is Default.`;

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

/**
 * Asks for the launch, one at a time, at the room the page last had for a terminal, and opens the
 * new agent's page. `onGone` is called when it is refused as what it names has gone, and it names a
 * conversation.
 */
function useStart(onStarted: Starting["onStarted"], onGone: () => void) {
  const actions = useLaunchActions();
  const lastRoom = useLastRoom();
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
    // Without its size, so a try again from a window resized since is the same launch.
    const asked = JSON.stringify(launch);
    const key = unsettled.current?.asked === asked ? unsettled.current.key : actions.newKey();
    unsettled.current = { asked, key };
    actions.launch({ ...launch, ...lastRoom() }, key).then(
      (id) => {
        onStarted(() => go({ name: "agent", id }));
        void announce(id, launch.name);
      },
      (error: unknown) => {
        if (!mayHaveStarted(error)) unsettled.current = null;
        setRefused({ why: failureOf(error), about: aboutOf(error, launch) });
        if (refusalOf(error).code === "not_found" && launch.session !== undefined) onGone();
        setPending(false);
      },
    );
  };
  return { start, pending, refused, forgetRefusal: () => setRefused(null) };
}

/** The most folders offered. */
const MOST_RECENT = 3;

interface FoldersProps {
  readonly isDisabled: boolean;
  readonly folders: readonly string[];
  readonly onPick: (folder: string) => void;
}

/** Offers the first few of `folders`; none is chosen for the person. */
function Folders({ isDisabled, folders, onPick }: FoldersProps) {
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
function LastUsed(props: Omit<FoldersProps, "folders">) {
  const live = useRecentFolders();
  const used = (live.status === "loading" ? undefined : live.data) ?? [];
  return <Folders {...props} folders={used.map(({ folder }) => folder)} />;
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
  /** What a start gives as its project. */
  readonly project?: NameOrNone;
  /** The folders its agents are in, to offer where the start's isn't known; none for Solo. */
  readonly folders?: readonly string[];
  /** Where it starts, if that is known and the person hasn't asked for another. */
  readonly folder?: string | undefined;
  readonly why?: string;
}

/** Solo is ready at once: a start in it asks for no project, or it would get its folder's name. */
const IN_NONE: Chosen = { choice: SOLO, status: "ready", project: { none: true } };

/** The project chosen, Solo at first, which is read as it is chosen. */
function useProjectChoice() {
  const actions = useLaunchActions();
  const [chosen, setChosen] = useState<Chosen>(IN_NONE);
  const choose = (choice: ProjectChoice) => {
    if (choice.project === undefined) {
      setChosen(IN_NONE);
      return;
    }
    const reading: Chosen = { choice, status: "reading" };
    setChosen(reading);
    /** Settles this choice's read, unless another choice has been made since. */
    const land = (found: Omit<Chosen, "choice">) =>
      setChosen((now) => (now === reading ? { choice, ...found } : now));
    actions.projectOf(choice.project.agents.map(({ id }) => id)).then(
      ({ name, folder, folders }) =>
        land(
          name === null
            ? { status: "failed", why: "Its name is too long to start an agent in." }
            : { status: "ready", project: name, folders, folder: folder ?? undefined },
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
const PLAIN: Pick<RoleDefinition, "key" | "title" | "description" | "needs"> = {
  key: "",
  title: "Plain",
  description: "No role, and no instructions from Bazhen. For a quick question or another repo.",
  needs: [],
};

/** The role an agent of a project starts in unless the person picks another. */
const PROJECT_ROLE = "worker";

/**
 * The role picked, or else the default: Plain for Solo, and Worker for a project. Solo turns off a
 * role that needs a project, as the daemon would start it all the same; picked before, it is the
 * choice again once a project is.
 */
function useRoleChoice(isOpen: boolean, isSolo: boolean) {
  const read = useRoles(isOpen);
  const [picked, pick] = useState<string | null>(null);
  const roles = [...(read.status === "ready" ? read.roles : []), PLAIN].map((role) => ({
    ...role,
    isOff: isSolo && role.needs.includes("project"),
  }));
  const isPickedOff = roles.some((one) => one.isOff && one.key === picked);
  const key = (isPickedOff ? null : picked) ?? (isSolo ? PLAIN.key : PROJECT_ROLE);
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
  // Its edge is seen whole with the room above and below it that it has at its side.
  const room = wanted.left - shown.left;
  const [above, below] = [shown.top + room - wanted.top, wanted.bottom + room - shown.bottom];
  if (above > 0) list.scrollTop -= above;
  else if (below > 0) list.scrollTop += below;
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
  const off = roles.filter(({ isOff }) => isOff).map(({ title }) => title);
  return (
    <>
      <fieldset
        className="start-agent-roles start-agent-group"
        disabled={isDisabled}
        aria-describedby={off.length === 0 ? undefined : `${id}-off`}
      >
        <legend>Role</legend>
        {/* Focus passes over a radio that is off, so the group says why for whoever can't see it. */}
        {off.length > 0 && (
          <p id={`${id}-off`} hidden>
            {`Needs a project: ${off.join(", ")}.`}
          </p>
        )}
        <div ref={list} className="start-agent-role-list">
          {roles.map(({ key, title, description, isOff }) => (
            <label key={key} className="start-agent-role">
              <input
                type="radio"
                name={id}
                value={key}
                checked={key === role?.key}
                disabled={isOff}
                onChange={() => pick(key)}
              />
              <span className="start-agent-role-title">{title}</span>{" "}
              {isOff ? <span className="start-agent-role-needs">Needs a project</span> : null}{" "}
              <span className="start-agent-role-description">{description}</span>
            </label>
          ))}
        </div>
      </fieldset>
      <Problem id={`${id}-problem`} why={why} />
    </>
  );
}

/** A model picked, and the harness it is one of. */
interface PickedModel {
  readonly of: HarnessId;
  readonly model: HarnessModel;
}

function StartForm({ isOpen, onOpenChange, onStarted }: Starting) {
  const [directory, setDirectory] = useState("");
  const [harness, setHarness] = useState<HarnessId>("claude-code");
  const [pickedMode, setPickedMode] = useState<PermissionMode | null>(null);
  /** The mode picked where the harness offers it, and none where it doesn't. */
  const mode = pickedMode !== null && modeName(harness, pickedMode) ? pickedMode : null;
  const models = useModelLists();
  const [pickedModel, setPickedModel] = useState<PickedModel | null>(null);
  /** Each harness has models of its own, so one picked holds for its own alone. */
  const model = pickedModel?.of === harness ? pickedModel.model : null;
  /** The conversation picked to go on from, and what lists it. */
  const [picked, setPicked] = useState<{ of: string; conversation: Conversation } | null>(null);
  const [name, setName] = useState("");
  const [nameProblem, setNameProblem] = useState<string | null>(null);
  const [gone, setGone] = useState(0);
  const { start, pending, refused, forgetRefusal } = useStart(onStarted, () => {
    setPicked(null);
    setGone((times) => times + 1);
  });
  const pickFolder = (folder: string) => {
    setDirectory(folder);
    forgetRefusal();
  };
  const { projects } = useProjects();
  const project = useProjectChoice();
  const cwd = project.folder ?? directory.trim();
  /** Whether Directory takes focus as it is drawn: not when it is back for another project. */
  const [takesFocus, setTakesFocus] = useState(true);
  const roleChoice = useRoleChoice(isOpen, project.isSolo);
  const { role } = roleChoice;
  const canStart = cwd !== "" && project.status === "ready" && role !== null;
  const defaultName = useDefaultName(
    isOpen && project.status === "ready" ? cwd : "",
    project.project,
  );
  /** Each harness has conversations of its own in each folder, so one picked holds there alone. */
  const lister = `${harness} ${cwd}`;
  const continued = picked?.of === lister ? picked.conversation : null;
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
      ...(project.project === undefined ? {} : { project: project.project }),
      ...(role.key === PLAIN.key ? { instructions: "none" as const } : { role: role.key }),
      ...(model === null ? {} : { model: model.id }),
      ...(mode === null ? {} : { permissionMode: mode }),
      ...(continued === null ? {} : { session: continued.id }),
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
    model === null ? null : `model: ${modelLabel(model, models.of(harness))}`,
    mode === null ? null : `permissions: ${modeName(harness, mode)}`,
    continued === null ? null : "past conversation",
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
              {pending
                ? waitOf(projects, harness)
                : [droppedMode(harness, pickedMode), droppedModel(harness, pickedModel, models)]
                    .filter(Boolean)
                    .join(" ")}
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
                onChange={(event) => setDirectory(event.target.value)}
              />
            </label>
            <Problem id={`${id}-directory`} why={directoryProblem} />
            {project.isSolo ? (
              <LastUsed isDisabled={pending} onPick={pickFolder} />
            ) : (
              <Folders isDisabled={pending} folders={project.folders ?? []} onPick={pickFolder} />
            )}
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
        <MoreField
          harness={harness}
          models={models}
          model={model}
          mode={mode}
          cwd={cwd}
          folderStatus={project.status}
          gone={gone}
          continued={continued}
          isDisabled={pending}
          onModel={(chosen) =>
            setPickedModel(chosen === null ? null : { of: harness, model: chosen })
          }
          onMode={setPickedMode}
          onContinue={(conversation) =>
            setPicked(conversation === null ? null : { of: lister, conversation })
          }
        />
        <Problem id={`${id}-start`} why={refusalFor(null)} />
      </form>
    </Dialog>
  );
}
