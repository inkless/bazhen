import type {
  HarnessId,
  HarnessModel,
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
  mayBeDone,
  useStartPreview,
  useLaunchActions,
} from "../../subjects/launch.ts";
import { type ModelLists, useModelLists } from "../../subjects/models.ts";
import type { Conversation } from "../../subjects/conversations.ts";
import { useRecentFolders } from "../../subjects/folders.ts";
import { type ReadLaunchers, useLaunchers } from "../../subjects/launchers.ts";
import { type SavedProject, useProjectActions, useSavedProjects } from "../../subjects/projects.ts";
import { refusalOf } from "../../subjects/refusal.ts";
import { useRoles } from "../../subjects/roles.ts";
import { useLastRoom } from "../../terminal/last-room.ts";
import { harnessName } from "../agent/agent.ts";
import { CommandOf } from "../agent/LauncherWords.tsx";
import { checkAgentName } from "../agent/RenameAgent.tsx";
import { RoleIcon } from "../fleet/RoleIcon.tsx";
import { failureOf } from "../needs-you/NeedRowView.tsx";
import { modelLabel } from "./ModelField.tsx";
import { modeName, MoreField } from "./MoreField.tsx";
import { checkProjectName, ProjectNameField } from "./NewProject.tsx";
import { choiceOf, choicesOf, currentIn, useProjectChoice } from "./project-choice.ts";
import { ProjectField } from "./ProjectField.tsx";
import {
  CLAUDE_CODE,
  currentOf,
  HARNESSES,
  modelsOf,
  type StartWith,
  startsWith,
} from "./start-with.ts";
import "./start-agent.css";

/** What a start waits on in each phase, for the harness of the name given. */
const WAITS_ON: Readonly<Record<StartPhase, (harness: string) => string>> = {
  installing: (harness) =>
    `${harness} is installing first. That happens once, and can take a few minutes.`,
};

/**
 * What a start on `harness` waits on now, if anything is worth saying. Its own agent isn't known
 * until it is answered, but every start on a harness waits on the same install, except through a
 * launcher, which brings its own.
 */
function waitOf(projects: readonly Project[], { harness, launcher }: StartWith): string | null {
  if (launcher !== null) return null;
  const phase = projects
    .flatMap(({ agents }) => agents)
    .find((agent) => agent.harness === harness && agent.startPhase !== null)?.startPhase;
  return phase == null ? null : WAITS_ON[phase](harnessName(harness));
}

/** Says that `picked` is dropped, as `harness` lacks it: Default may ask less than it did. */
function droppedMode(harness: HarnessId, picked: PermissionMode | null): string | null {
  if (picked === null || modeName(harness, picked)) return null;
  const other = HARNESSES.find((one) => modeName(one.harness, picked));
  const words = other && modeName(other.harness, picked);
  return `${harnessName(harness)} has no “${words}”, so its permissions are Default.`;
}

/** Says that the model picked for `of` is dropped, as what starts instead has models of its own. */
const droppedModel = (startWith: StartWith, picked: PickedModel | null, models: ModelLists) =>
  picked === null || picked.of.id === startWith.id
    ? null
    : `${modelLabel(picked.model, modelsOf(picked.of, models))} is ${picked.of.name}'s, so the model is Default.`;

/** The dialog that starts an agent. Each opening starts from an empty form. */
export function StartAgent({ isOpen, ...starting }: Starting) {
  const [opening, setOpening] = useState({ isOpen, count: 0 });
  if (opening.isOpen !== isOpen) {
    setOpening({ isOpen, count: opening.count + (isOpen ? 1 : 0) });
  }
  return <StartForm key={opening.count} isOpen={isOpen} {...starting} />;
}

/** The field a refusal is about; null for one about the start as a whole. */
type About = "project" | "directory" | "name" | null;

/** Why a launch was refused, and what that is about. */
interface Refused {
  readonly why: string;
  readonly about: About;
}

/**
 * The field a refusal of `launch` is about, as near as the daemon's code tells: only a name taken
 * conflicts, and once the name is checked only the folder can be invalid. Or the role or launcher,
 * if one is asked for and has gone since it was read, so then it is said of the start as a whole.
 */
function aboutOf(error: unknown, launch: AgentLaunch): About {
  const { code } = refusalOf(error);
  if (code === "invalid_request") {
    return launch.role === undefined && launch.launcher === undefined ? "directory" : null;
  }
  return code === "conflict" && launch.name !== undefined ? "name" : null;
}

/** The field a refusal to save a project is about: its name is checked, so only the folder is invalid. */
function aboutSave(error: unknown): About {
  const { code } = refusalOf(error);
  if (code === "invalid_request") return "directory";
  return code === "conflict" ? "project" : null;
}

/** Gives a request's key: the same for one asked again as it was, until its outcome is known. */
function useKeyOf(newKey: () => string) {
  const unsettled = useRef<{ asked: string; key: string } | null>(null);
  return {
    keyOf: (request: object) => {
      const asked = JSON.stringify(request);
      const key = unsettled.current?.asked === asked ? unsettled.current.key : newKey();
      unsettled.current = { asked, key };
      return key;
    },
    settle: () => {
      unsettled.current = null;
    },
  };
}

type NewProject = Pick<SavedProject, "name" | "folder">;

interface StartEvents extends Pick<Starting, "onStarted"> {
  /** The launch is refused as what it names has gone, and it names a conversation. */
  readonly onGone: () => void;
  /** The launch is refused as its launcher isn't as the person was shown it. */
  readonly onLauncherChanged: () => void;
  /** The new project is saved, and the agent to start in it isn't started. */
  readonly onSavedAlone: (project: SavedProject) => void;
}

/**
 * Asks for the launch, one at a time, at the room the page last had for a terminal, and opens the
 * new agent's page. A launch in a new project saves that first.
 */
function useStart({ onStarted, onGone, onLauncherChanged, onSavedAlone }: StartEvents) {
  const actions = useLaunchActions();
  const projects = useProjectActions();
  const lastRoom = useLastRoom();
  const { show } = useToast();
  const [pending, setPending] = useState(false);
  const [refused, setRefused] = useState<Refused | null>(null);
  /** The project whose save had no clear answer: it may be saved, and the list then has it. */
  const [unsure, setUnsure] = useState<NewProject | null>(null);
  const launches = useKeyOf(() => actions.newKey());
  const saves = useKeyOf(() => actions.newKey());
  /** Says the agent of `id` started, by the name asked for, or else by the one it was given. */
  const announce = async (id: string, asked: string | undefined) => {
    const name = asked ?? (await actions.nameOf(id).catch(() => "an agent"));
    show(`Started ${name}.`);
  };
  const open = (
    launch: AgentLaunch,
    go: ReturnType<typeof navigateFromHere>,
    made: SavedProject | null,
  ) => {
    // Without its size, so a try again from a window resized since is the same launch.
    const key = launches.keyOf(launch);
    actions.launch({ ...launch, ...lastRoom() }, key).then(
      (id) => {
        onStarted(() => go({ name: "agent", id }));
        void announce(id, launch.name);
      },
      (error: unknown) => {
        const isUnsure = mayBeDone(error);
        if (!isUnsure) launches.settle();
        const why = failureOf(error);
        const saved = isUnsure
          ? `Saved ${made?.name}. Its agent may have started: Start is safe to press again, and won't start a second one.`
          : `Saved ${made?.name}, but its agent didn't start:`;
        setRefused({
          why: made === null ? why : `${saved} ${why}`.trimEnd(),
          about: aboutOf(error, launch),
        });
        if (made !== null) onSavedAlone(made);
        const { code } = refusalOf(error);
        if (code === "not_found" && launch.session !== undefined) onGone();
        if (code === "launcher_changed") onLauncherChanged();
        setPending(false);
      },
    );
  };
  /** Starts `launch`, in a project it saves first where `project` is given. */
  const start = (launch: AgentLaunch, project?: NewProject) => {
    if (pending) return;
    // Before the save too, so nobody who has gone elsewhere during it is taken away from there.
    const go = navigateFromHere();
    setPending(true);
    setRefused(null);
    if (project === undefined) {
      open(launch, go, null);
      return;
    }
    projects.save(project, saves.keyOf(project)).then(
      (made) => {
        saves.settle();
        setUnsure(null);
        // As it was typed, which is what a try again gives.
        open(launch, go, { ...made, ...project });
      },
      (error: unknown) => {
        if (mayBeDone(error)) setUnsure(project);
        else saves.settle();
        setRefused({ why: failureOf(error), about: aboutSave(error) });
        setPending(false);
      },
    );
  };
  /** Says that the project whose save had no clear answer is saved, once the list has it. */
  const foundSaved = (name: string) => {
    setUnsure(null);
    setRefused({
      why: `Saved ${name}, but its agent isn't started yet. Press Start to start it.`,
      about: null,
    });
  };
  return { start, pending, refused, unsure, foundSaved, forgetRefusal: () => setRefused(null) };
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

/** The choice of no role, which no role's key can be. */
const PLAIN: Pick<RoleDefinition, "key" | "title" | "description" | "needs" | "icon" | "color"> = {
  key: "",
  title: "Plain",
  description: "No role, and no instructions from Bazhen. For a quick question or another repo.",
  needs: [],
  icon: null,
  color: null,
};

/** The role an agent of a project starts in unless the person picks another. */
const PROJECT_ROLE = "worker";

/**
 * The role picked, or else the default: Plain for Solo, and Worker for a project. Solo turns off a
 * role that needs a project, as the daemon would start it all the same; picked before, it is the
 * choice again once a project is.
 */
function useRoleChoice(isOpen: boolean, isSolo: boolean) {
  const { read, readAgain } = useRoles(isOpen);
  const [picked, pick] = useState<string | null>(null);
  const roles = [...(read.status === "ready" ? read.roles : []), PLAIN].map((role) => ({
    ...role,
    isOff: isSolo && role.needs.includes("project"),
  }));
  const isPickedOff = roles.some((one) => one.isOff && one.key === picked);
  const key = (isPickedOff ? null : picked) ?? (isSolo ? PLAIN.key : PROJECT_ROLE);
  const role = roles.find((one) => one.key === key) ?? (read.status === "loading" ? null : PLAIN);
  const why = read.status === "failed" ? `Couldn't read the roles: ${failureOf(read.error)}` : null;
  /** Whether the person picked it, and it isn't the project's own. */
  const isPicked = role !== null && role.key === picked;
  const isReading = read.status === "loading";
  return { roles, role, isPicked, isReading, why, pick, readAgain };
}

interface RoleFieldProps extends ReturnType<typeof useRoleChoice> {
  readonly id: string;
  readonly isDisabled: boolean;
}

/**
 * Scrolls `list` alone, and no further than it takes to show its checked role whole: from where it
 * is for a role the person picked, and else from its top, so the roles above it show if they fit.
 */
function showChecked(list: HTMLElement, isPicked: boolean) {
  const row = list.querySelector(":checked")?.closest("label");
  if (row == null) return;
  if (!isPicked) list.scrollTop = 0;
  const [shown, wanted] = [list.getBoundingClientRect(), row.getBoundingClientRect()];
  // Its edge is seen whole with the room above and below it that it has at its side.
  const room = wanted.left - shown.left;
  const [above, below] = [shown.top + room - wanted.top, wanted.bottom + room - shown.bottom];
  if (above > 0) list.scrollTop -= above;
  else if (below > 0) list.scrollTop += below;
}

/** The role list's ref, which keeps the role of `key` in view as it is chosen and as the list shrinks. */
function useCheckedInView(key: string | undefined, isPicked: boolean) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const list = ref.current;
    if (list === null || key === undefined) return undefined;
    // It reports once as it starts, which shows the role just chosen.
    const observer = new ResizeObserver(() => showChecked(list, isPicked));
    observer.observe(list);
    return () => observer.disconnect();
  }, [key, isPicked]);
  return ref;
}

function RoleField({ id, isDisabled, ...choice }: RoleFieldProps) {
  const { roles, role, isPicked, isReading, why, pick, readAgain } = choice;
  const list = useCheckedInView(role?.key, isPicked);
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
          {roles.map(({ key, title, description, icon, color, isOff }) => (
            <label key={key} className="start-agent-role">
              <input
                type="radio"
                name={id}
                value={key}
                checked={key === role?.key}
                disabled={isOff}
                onChange={() => pick(key)}
              />
              <span className="start-agent-role-title">
                <RoleIcon role={{ icon, color }} />
                {title}
              </span>{" "}
              {isOff ? <span className="start-agent-role-needs">Needs a project</span> : null}{" "}
              <span className="start-agent-role-description">{description}</span>
            </label>
          ))}
        </div>
      </fieldset>
      {isReading && (
        <p className="start-agent-hint" role="status">
          Reading the roles…
        </p>
      )}
      <Problem id={`${id}-problem`} why={why} />
      {why !== null && (
        <Button
          size="sm"
          isDisabled={isDisabled}
          onPress={() => {
            // The button goes as the roles are read, so focus goes to the ones there are.
            list.current?.querySelector<HTMLElement>("input:not([disabled])")?.focus();
            readAgain();
          }}
        >
          Read the roles again
        </Button>
      )}
    </>
  );
}

interface HarnessFieldProps {
  readonly choices: readonly StartWith[];
  readonly startWith: StartWith;
  readonly read: ReadLaunchers;
  readonly isDisabled: boolean;
  readonly onChoose: (startWith: StartWith) => void;
}

/** What a start through a launcher runs, and that agents can use it too once a person has. */
function LauncherHint({ startWith: { harness, launcher, problem } }: { startWith: StartWith }) {
  if (launcher === null || problem !== null) return null;
  return (
    <>
      {harnessName(harness)}, started with <CommandOf launcher={launcher} />.
      {launcher.started === "changed" && " The launcher has changed since you last started it."}
      {launcher.started !== "yes" && " Once you start it, your agents can use it too."}
    </>
  );
}

/** Which harness starts, or which launcher it starts through; and why any launcher can't. */
function HarnessField({ choices, startWith, read, isDisabled, onChoose }: HarnessFieldProps) {
  const id = useId();
  const unlisted = choices.some((one) => one.id === startWith.id) ? [] : [startWith];
  const unusable = [...choices, ...unlisted].filter(({ problem }) => problem !== null);
  const why =
    read.status === "failed"
      ? `Couldn't read the launchers: ${failureOf(read.error)}`
      : read.status === "ready" && read.problem !== null
        ? `The launchers in config.toml can't be used: ${read.problem}`
        : null;
  const says = choices.length > HARNESSES.length || unusable.length > 0 || why !== null;
  return (
    <div className="start-agent-field start-agent-group">
      <span aria-hidden="true" className="start-agent-label">
        Harness
      </span>
      <SegmentedControl
        mode="radio"
        label="Harness"
        {...(says ? { describedBy: id } : {})}
        items={choices.map((one) => ({
          id: one.id,
          label: one.name,
          isDisabled: isDisabled || one.problem !== null,
        }))}
        selected={startWith.id}
        onSelect={(chosen) => {
          const one = choices.find((choice) => choice.id === chosen);
          if (one !== undefined) onChoose(one);
        }}
      />
      {says && (
        <div id={id}>
          <p className="start-agent-hint" role="status">
            <LauncherHint startWith={startWith} />
          </p>
          {unusable.map((one) => (
            <p key={one.id} className="start-agent-hint">
              {one.name} can't be used: {one.problem}.
            </p>
          ))}
          {why !== null && <p className="start-agent-hint">{why}</p>}
        </div>
      )}
    </div>
  );
}

/** A model picked, and what it is one of. */
interface PickedModel {
  readonly of: StartWith;
  readonly model: HarnessModel;
}

function StartForm({ isOpen, onOpenChange, onStarted, project: startsIn }: Starting) {
  const [directory, setDirectory] = useState("");
  const { read: launchers, readAgain: readLaunchersAgain } = useLaunchers(isOpen);
  const harnesses = startsWith(launchers);
  const [pickedStart, setPickedStart] = useState(CLAUDE_CODE);
  const startWith = currentOf(pickedStart, launchers);
  const { harness, launcher } = startWith;
  const [pickedMode, setPickedMode] = useState<PermissionMode | null>(null);
  /** The mode picked where the harness offers it, and none where it doesn't. */
  const mode = pickedMode !== null && modeName(harness, pickedMode) ? pickedMode : null;
  const models = useModelLists(isOpen);
  const [pickedModel, setPickedModel] = useState<PickedModel | null>(null);
  /** Each harness and launcher has models of its own, so one picked holds for its own alone. */
  const model = pickedModel?.of.id === startWith.id ? pickedModel.model : null;
  /** The conversation picked to go on from, and what lists it. */
  const [picked, setPicked] = useState<{ of: string; conversation: Conversation } | null>(null);
  const [name, setName] = useState("");
  const [nameProblem, setNameProblem] = useState<string | null>(null);
  const [gone, setGone] = useState(0);
  const startButton = useRef<HTMLButtonElement>(null);
  const { start, pending, refused, unsure, foundSaved, forgetRefusal } = useStart({
    onStarted,
    onGone: () => {
      setPicked(null);
      setGone((times) => times + 1);
    },
    onLauncherChanged: readLaunchersAgain,
    onSavedAlone: (saved) => standOn(saved),
  });
  /** Whether the person is done with Directory for now, so what is wrong with it can be said. */
  const [leftDirectory, setLeftDirectory] = useState(false);
  const pickFolder = (folder: string) => {
    setDirectory(folder);
    setLeftDirectory(true);
    forgetRefusal();
  };
  const { projects } = useProjects();
  const saved = useSavedProjects();
  const savedProjects = (saved.status === "loading" ? undefined : saved.data) ?? [];
  const choices = choicesOf(projects, savedProjects);
  const [first] = useState(() => choiceOf(choices, startsIn));
  const project = useProjectChoice(first, isOpen);
  const [newName, setNewName] = useState("");
  const [newNameProblem, setNewNameProblem] = useState<string | null>(null);
  const standOn = (one: SavedProject) =>
    project.choose({ id: one.id, name: one.name, note: "", saved: one });
  /** The new project the list has though its save had no clear answer. */
  const landed =
    unsure !== null && project.isNew && !pending
      ? savedProjects.find((one) => one.name === unsure.name)
      : undefined;
  const isLandedNamed = landed !== undefined && newName.trim() === landed.name;
  // Nothing was changed since the save, or its refusal wouldn't show.
  if (isLandedNamed && refused !== null) {
    standOn(landed);
    foundSaved(landed.name);
  }
  // The list has a project being saved before its save is answered, and neither is another's name.
  const others = pending ? [] : choices.filter(({ id }) => id !== landed?.id);
  const checkedNew = project.isNew ? checkProjectName(newName, others) : null;
  const inProject = checkedNew !== null && "name" in checkedNew ? checkedNew.name : project.project;
  const cwd = project.folder ?? directory.trim();
  /** Whether Directory takes focus as it is drawn: not when it is back for another project. */
  const [takesFocus, setTakesFocus] = useState(
    first.project === undefined && first.saved === undefined,
  );
  const roleChoice = useRoleChoice(isOpen, project.isSolo);
  const { role } = roleChoice;
  const isNamed = !project.isNew || newName.trim() !== "";
  const isUsable = startWith.problem === null;
  const canStart = cwd !== "" && project.status === "ready" && role !== null && isNamed && isUsable;
  const preview = useStartPreview(isOpen && project.status === "ready" ? cwd : "", inProject);
  // With no project named yet, the daemon names the agent for the folder, which it won't be.
  const defaultName = inProject === undefined ? null : preview.name;
  /** Each harness has conversations of its own in each folder, so one picked holds there alone. */
  const lister = `${harness} ${cwd}`;
  const continued = picked?.of === lister ? picked.conversation : null;
  const id = useId();
  const refusalFor = (about: About) =>
    refused !== null && refused.about === about ? refused.why : null;
  const folderProblem = preview.refusal === null ? null : failureOf(preview.refusal);
  /** A start in a role is refused for its folder in the same words. */
  const isOfFolder = folderProblem !== null && refusalFor(null) === folderProblem;
  const saysFolder = project.folder !== undefined || leftDirectory || isOfFolder;
  const directoryProblem = refusalFor("directory") ?? (saysFolder ? folderProblem : null);
  const newNameWrong = newNameProblem ?? refusalFor("project");
  const nameWrong = nameProblem ?? refusalFor("name");
  /** Marks a field wrong for `why`, and has the words read out with it. */
  const wrong = (field: string, why: string | null) => ({
    "aria-invalid": why !== null,
    "aria-describedby": why === null ? undefined : `${id}-${field}`,
  });

  const newNameField = useRef<HTMLInputElement>(null);
  const directoryField = useRef<HTMLInputElement>(null);
  const nameField = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (refused === null) return;
    if (refused.about === "project") newNameField.current?.focus();
    if (refused.about === "directory" || isOfFolder) directoryField.current?.focus();
    if (refused.about === "name") nameField.current?.focus();
    // The fields of a new project go once it is saved, and one of them may have had focus.
    if (document.activeElement === document.body) startButton.current?.focus();
  }, [refused, isOfFolder]);

  const submit = (event: SubmitEvent) => {
    event.preventDefault();
    if (!canStart) return;
    if (isLandedNamed) {
      standOn(landed);
      foundSaved(landed.name);
      return;
    }
    const checkedName = name.trim() === "" ? null : checkAgentName(name.trim());
    const isNewWrong = checkedNew !== null && "problem" in checkedNew;
    const isNameWrong = checkedName !== null && "problem" in checkedName;
    if (isNewWrong || isNameWrong) {
      setNewNameProblem(isNewWrong ? checkedNew.problem : null);
      setNameProblem(isNameWrong ? checkedName.problem : null);
      const directoryWrong = directoryProblem === null ? null : directoryField.current;
      (isNewWrong ? newNameField.current : (directoryWrong ?? nameField.current))?.focus();
      return;
    }
    const toSave = checkedNew === null ? undefined : { name: checkedNew.name, folder: cwd };
    const asked = {
      harness,
      ...(launcher === null ? {} : { launcher: launcher.name }),
      ...(launcher?.digest ? { launcherDigest: launcher.digest } : {}),
      cwd,
      ...(inProject === undefined ? {} : { project: inProject }),
      ...(role.key === PLAIN.key ? { instructions: "none" as const } : { role: role.key }),
      ...(model === null ? {} : { model: model.id }),
      ...(mode === null ? {} : { permissionMode: mode }),
      ...(continued === null ? {} : { session: continued.id }),
      ...(checkedName === null ? {} : { name: checkedName.name }),
    };
    start(asked, toSave);
  };

  const summary = [
    name.trim() || defaultName,
    startWith.name,
    role?.title,
    model === null ? null : `model: ${modelLabel(model, modelsOf(startWith, models))}`,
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
                ? waitOf(projects, startWith)
                : [droppedMode(harness, pickedMode), droppedModel(startWith, pickedModel, models)]
                    .filter(Boolean)
                    .join(" ")}
            </p>
          </div>
          <Button
            ref={startButton}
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
          choices={choices}
          currentId={currentIn(choices, project.choice)}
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
        <Problem
          id={`${id}-saved`}
          why={
            saved.status === "error"
              ? `Couldn't read the saved projects: ${saved.error.message}`
              : null
          }
        />
        {project.isNew && (
          <>
            <ProjectNameField
              ref={newNameField}
              value={newName}
              isDisabled={pending}
              wrong={wrong("new", newNameWrong)}
              onChange={(value) => {
                setNewName(value);
                setNewNameProblem(null);
              }}
              onBlur={() => {
                if (newName.trim() === "" || checkedNew === null) return;
                setNewNameProblem("problem" in checkedNew ? checkedNew.problem : null);
              }}
            />
            <Problem id={`${id}-new`} why={newNameWrong} />
            {landed !== undefined && (
              <p className="start-agent-hint" role="status">
                {landed.name} was saved, and is in the list.
              </p>
            )}
          </>
        )}
        {project.folder === undefined ? (
          <>
            <label className="start-agent-field">
              <span className="start-agent-label">Directory</span>
              <input
                ref={directoryField}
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
                  setLeftDirectory(false);
                }}
                onBlur={() => setLeftDirectory(true)}
              />
            </label>
            <Problem id={`${id}-directory`} why={directoryProblem} />
            {project.status === "ready" && project.folders === undefined ? (
              <LastUsed isDisabled={pending} onPick={pickFolder} />
            ) : (
              <Folders isDisabled={pending} folders={project.folders ?? []} onPick={pickFolder} />
            )}
          </>
        ) : (
          <>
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
            <Problem id={`${id}-directory`} why={directoryProblem} />
          </>
        )}
        <HarnessField
          choices={harnesses}
          startWith={startWith}
          read={launchers}
          isDisabled={pending}
          onChoose={setPickedStart}
        />
        <RoleField {...roleChoice} id={`${id}-role`} isDisabled={pending} />
        <label className="start-agent-field start-agent-group">
          <span className="start-agent-label">Name</span>
          <input
            ref={nameField}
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
          startWith={startWith}
          models={models}
          model={model}
          mode={mode}
          cwd={cwd}
          folderStatus={project.status}
          gone={gone}
          continued={continued}
          isDisabled={pending}
          onModel={(chosen) =>
            setPickedModel(chosen === null ? null : { of: startWith, model: chosen })
          }
          onMode={setPickedMode}
          onContinue={(conversation) =>
            setPicked(conversation === null ? null : { of: lister, conversation })
          }
        />
        <Problem id={`${id}-start`} why={isOfFolder ? null : refusalFor(null)} />
      </form>
    </Dialog>
  );
}
