import type {
  HarnessId,
  HarnessModel,
  PermissionMode,
  PresetDefinition,
  StartPhase,
} from "@bazhen/protocol/web";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { Dialog } from "@bazhen/web-ui/Dialog.tsx";
import { type SubmitEvent, useEffect, useId, useRef, useState } from "react";
import { type Project, useProjects } from "../../shell/project.tsx";
import { navigateFromHere } from "../../shell/router.tsx";
import type { Starting } from "../../shell/Shell.tsx";
import { LONG_MS, useToast } from "../../shell/toasts.tsx";
import { AgentLabel, atName } from "../../subjects/agent-name.tsx";
import {
  type AgentLaunch,
  type Launched,
  mayBeDone,
  useStartPreview,
  useLaunchActions,
} from "../../subjects/launch.ts";
import { type ModelLists, useModelLists } from "../../subjects/models.ts";
import type { Conversation } from "../../subjects/conversations.ts";
import { useRecentFolders } from "../../subjects/folders.ts";
import { useLaunchers } from "../../subjects/launchers.ts";
import { useProjectRows } from "../../subjects/projects.ts";
import { failureOf, refusalOf } from "../../subjects/refusal.ts";
import { NO_PRESET, usePresets } from "../../subjects/presets.ts";
import { useLastRoom } from "../../terminal/last-room.ts";
import { harnessName, MAY_WAIT_FOR_SIGN_IN } from "../agent/agent.ts";
import { checkAgentName } from "../agent/RenameAgent.tsx";
import { PresetIcon } from "../fleet/PresetIcon.tsx";
import { useKeyOf } from "../request-key.ts";
import { useEffortChoice } from "./efforts.ts";
import { FolderField, Problem, showWhole } from "./fields.tsx";
import { modelLabel } from "./ModelField.tsx";
import { modeName, MoreField } from "./MoreField.tsx";
import { useProjectChoice } from "./project-choice.ts";
import { ProjectField } from "./ProjectField.tsx";
import { useRemoteChoice } from "./remote-choice.ts";
import { RemoteFields } from "./RemoteFields.tsx";
import {
  CLAUDE_CODE,
  currentOf,
  HARNESSES,
  modelsOf,
  ownEffort,
  type StartWith,
  startsWith,
} from "./start-with.ts";
import { StartWithField } from "./StartWithField.tsx";
import "./start-agent.css";

/**
 * What a start waits on now, if anything is worth saying. Its own agent isn't known until it is
 * answered, but every start on a harness waits on the same install, except through a launcher,
 * whose command starts a server of its own.
 */
function waitOf(projects: readonly Project[], { harness, launcher }: StartWith): string | null {
  const through: StartPhase = launcher === null ? "installing" : "launching";
  const waits = projects
    .flatMap(({ agents }) => agents)
    .some((agent) => agent.harness === harness && agent.startPhase === through);
  if (!waits) return null;
  return launcher === null
    ? `${harnessName(harness)} is installing first. That happens once, and can take a few minutes.`
    : `Starting ${harnessName(harness)} through ${launcher.name}. ${MAY_WAIT_FOR_SIGN_IN}`;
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
  // Read before it opens, so that they don't come in over what the person is about to press.
  useRecentFolders();
  return <StartForm key={opening.count} isOpen={isOpen} {...starting} />;
}

/** What is said of an agent whose effort is config.toml's and went to the harness as it is. */
const EFFORT_UNCHECKED =
  "The effort from config.toml wasn't checked: the harness didn't say which ones the model takes.";

/** The field a refusal is about; null for one about the start as a whole. */
type About = "directory" | "name" | null;

/** Why a launch was refused, and what that is about. */
interface Refused {
  readonly why: string;
  readonly about: About;
}

/**
 * The field a refusal of `launch` is about, as near as the daemon's code tells: only a name taken
 * conflicts, and once the name is checked only the folder can be invalid, or a project that has
 * gone, which the refusal then says by name, under the folder. Where it names a preset or a launcher,
 * which may have gone since it was read, or `hasEffort`, which its model may lack, it may be about
 * that as well, so it is said of the start as a whole.
 */
function aboutOf(error: unknown, launch: AgentLaunch, hasEffort: boolean): About {
  const { code } = refusalOf(error);
  // On another computer the folder is no field of this form's, and a session may be taken too.
  if (launch.remote !== undefined) {
    const isOfName = launch.remote.session === undefined && launch.name !== undefined;
    return code === "conflict" && isOfName ? "name" : null;
  }
  if (code === "invalid_request") {
    const isOfOther = launch.preset !== undefined || launch.launcher !== undefined || hasEffort;
    return isOfOther ? null : "directory";
  }
  return code === "conflict" && launch.name !== undefined ? "name" : null;
}

interface StartEvents extends Pick<Starting, "onStarted"> {
  /** The launch is refused as what it names has gone, and it names a conversation. */
  readonly onGone: () => void;
  /** The launch is refused as its launcher isn't as the person was shown it. */
  readonly onLauncherChanged: () => void;
  /** There is no way to the other computer now. */
  readonly onNotConnected: () => void;
}

/**
 * Asks for the launch, one at a time, at the room the page last had for a terminal, and opens the
 * new agent's page.
 */
function useStart({ onStarted, onGone, onLauncherChanged, onNotConnected }: StartEvents) {
  const actions = useLaunchActions();
  const lastRoom = useLastRoom();
  const { show } = useToast();
  const [pending, setPending] = useState(false);
  const [refused, setRefused] = useState<Refused | null>(null);
  const launches = useKeyOf(() => actions.newKey());
  /** Says the agent of `id` started, by the name asked for, or else by the one it was given. */
  const announce = async ({ id, effortUnchecked }: Launched, asked: string | undefined) => {
    const name = asked ?? (await actions.nameOf(id).catch(() => null));
    show(
      <>Started {name === null ? "an agent" : <AgentLabel label={atName(name)} />}.</>,
      effortUnchecked ? { detail: EFFORT_UNCHECKED, timeout: LONG_MS } : {},
    );
  };
  /** Starts `launch`, which `hasEffort` when it or config.toml names one. */
  const start = (launch: AgentLaunch, hasEffort: boolean) => {
    if (pending) return;
    const go = navigateFromHere();
    setPending(true);
    setRefused(null);
    // Without its size, so a try again from a window resized since is the same launch.
    const key = launches.keyOf(launch);
    actions.launch({ ...launch, ...lastRoom() }, key).then(
      (launched) => {
        onStarted(() => go({ name: "agent", id: launched.id }));
        void announce(launched, launch.name);
      },
      (error: unknown) => {
        if (!mayBeDone(error)) launches.settle();
        setRefused({ why: failureOf(error), about: aboutOf(error, launch, hasEffort) });
        const { code } = refusalOf(error);
        if (code === "not_found" && launch.session !== undefined) onGone();
        if (code === "launcher_changed") onLauncherChanged();
        if (code === "not_connected") onNotConnected();
        setPending(false);
      },
    );
  };
  return { start, pending, refused, forgetRefusal: () => setRefused(null) };
}

type Choice = Pick<PresetDefinition, "key" | "title" | "description" | "icon" | "color">;

/** The choices of no preset, whose keys no preset's can be. */
const without = (key: string, { title, says }: { title: string; says: string }): Choice => ({
  key,
  title,
  description: says,
  icon: null,
  color: null,
});
const STANDARD = without("", NO_PRESET.standard);
const MINIMAL = without("/minimal", NO_PRESET.minimal);

/** What a launch says of the choice of `key`: its preset, or how much an agent of none is told. */
function startedAs(key: string): Pick<AgentLaunch, "instructions" | "preset"> {
  if (key === STANDARD.key) return {};
  return key === MINIMAL.key ? { instructions: "none" } : { preset: key };
}

const isPreset = ({ key }: Choice) => key !== STANDARD.key && key !== MINIMAL.key;

/** The preset picked, or else Standard, which also stands in for one that has gone. */
function usePresetChoice(isOpen: boolean) {
  const { read, readAgain } = usePresets(isOpen);
  const [picked, pick] = useState(STANDARD.key);
  const presets: Choice[] = [STANDARD, MINIMAL, ...(read.status === "ready" ? read.presets : [])];
  const preset = presets.find((one) => one.key === picked) ?? STANDARD;
  const why =
    read.status === "failed" ? `Couldn't read the presets: ${failureOf(read.error)}` : null;
  const isReading = read.status === "loading";
  return { presets, preset, isReading, why, pick, readAgain };
}

interface PresetFieldProps extends ReturnType<typeof usePresetChoice> {
  readonly id: string;
  readonly isDisabled: boolean;
  readonly hasRead: boolean;
  readonly onRead: () => void;
}

function PresetField({ id, isDisabled, hasRead, onRead, ...choice }: PresetFieldProps) {
  const { presets, preset, isReading, why, pick, readAgain } = choice;
  const list = useRef<HTMLDivElement>(null);
  return (
    <>
      <fieldset className="start-agent-presets start-agent-group" disabled={isDisabled}>
        <legend>Start as</legend>
        <div ref={list} className="start-agent-preset-list">
          {presets.map(({ key, title, description, icon, color }) => (
            <label key={key} className="start-agent-preset picks">
              <input
                type="radio"
                name={id}
                value={key}
                checked={key === preset.key}
                onChange={() => pick(key)}
              />
              <span className="start-agent-preset-title">
                <PresetIcon preset={{ icon, color }} />
                {title}
              </span>{" "}
              <span className="start-agent-preset-description">{description}</span>
            </label>
          ))}
        </div>
        <div className="start-agent-read">
          <Button
            size="sm"
            icon="book-open"
            autoFocus={hasRead}
            isDisabled={isDisabled}
            onPress={onRead}
          >
            {isPreset(preset) ? "Read what this preset says" : "Read what presets say"}
          </Button>
        </div>
      </fieldset>
      {isReading && (
        <p className="start-agent-hint" role="status">
          Reading the presets…
        </p>
      )}
      <Problem id={`${id}-problem`} why={why} />
      {why !== null && (
        <Button
          size="sm"
          isDisabled={isDisabled}
          onPress={() => {
            // The button goes as the presets are read, so focus goes to the ones there are.
            list.current?.querySelector<HTMLElement>("input")?.focus();
            readAgain();
          }}
        >
          Read the presets again
        </Button>
      )}
    </>
  );
}

/** Where a launch on another computer says it starts here, which counts for its default name alone. */
const HOME = "~";

/** The label of the agent `id`, null for one that isn't in the lists. */
const labelOf = (projects: readonly Project[], id: string): string | null =>
  projects.flatMap(({ agents }) => agents).find((agent) => agent.id === id)?.label ?? null;

/** A model picked, and what it is one of. */
interface PickedModel {
  readonly of: StartWith;
  readonly model: HarnessModel;
}

function StartForm({
  isOpen,
  onOpenChange,
  onStarted,
  onRead,
  isAside,
  project: startsIn,
  asksProject = false,
}: Starting) {
  const [directory, setDirectory] = useState("");
  const { read: launchers, readAgain: readLaunchersAgain } = useLaunchers(isOpen);
  const harnesses = startsWith(launchers);
  const [pickedStart, setPickedStart] = useState(CLAUDE_CODE);
  const startWith = currentOf(pickedStart, launchers);
  const { harness, launcher } = startWith;
  const remote = useRemoteChoice(startWith, isOpen);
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
  const { start, pending, refused, forgetRefusal } = useStart({
    onStarted,
    onGone: () => {
      setPicked(null);
      setGone((times) => times + 1);
    },
    onLauncherChanged: readLaunchersAgain,
    onNotConnected: () => remote?.askAgain(),
  });
  /** Whether the person is done with Directory for now, so what is wrong with it can be said. */
  const [leftDirectory, setLeftDirectory] = useState(false);
  const pickFolder = (folder: string) => {
    setDirectory(folder);
    setLeftDirectory(true);
    forgetRefusal();
  };
  const { projects } = useProjects();
  const listed = useProjectRows();
  const none = projects.find(({ isNone }) => isNone);
  const project = useProjectChoice(startsIn ?? (asksProject ? undefined : none));
  /** Whether the project is still to be chosen: there is nothing to start in before. */
  const isUnchosen = asksProject && project.choice === undefined;
  const folder = project.folder ?? directory.trim();
  /** Whether Directory takes focus as it is drawn: not when it is back for another project. */
  const [takesFocus, setTakesFocus] = useState(project.isNone);
  const presetChoice = usePresetChoice(isOpen);
  /** Whether the person went to read what a preset says, so focus comes back to where they went. */
  const [hasRead, setHasRead] = useState(false);
  const { preset } = presetChoice;
  const isUsable = startWith.problem === null;
  const isReady = remote === null ? folder !== "" && isUsable : remote.launch !== null;
  const canStart = !isUnchosen && isReady;
  const cwd = remote === null ? folder : HOME;
  const preview = useStartPreview(isOpen ? cwd : "", project.project);
  const defaultName = preview.name;
  /** Each harness has conversations of its own in each folder, so one picked holds there alone. */
  const lister = `${harness} ${cwd}`;
  const continued = picked?.of === lister ? picked.conversation : null;
  const isContinued = continued !== null;
  const modelName = model && modelLabel(model, modelsOf(startWith, models));
  const { offered, effort, dropped, pick } = useEffortChoice(
    { startWith, model: model?.id ?? null, isContinued },
    models,
    modelName,
  );
  const id = useId();
  const refusalFor = (about: About) =>
    refused !== null && refused.about === about ? refused.why : null;
  const folderProblem = preview.refusal === null ? null : failureOf(preview.refusal);
  /** A start from a preset is refused for its folder in the same words. */
  const isOfFolder = folderProblem !== null && refusalFor(null) === folderProblem;
  const saysFolder = project.folder !== undefined || leftDirectory || isOfFolder;
  const directoryProblem = refusalFor("directory") ?? (saysFolder ? folderProblem : null);
  const nameWrong = nameProblem ?? refusalFor("name");
  /** Marks a field wrong for `why`, and has the words read out with it. */
  const wrong = (field: string, why: string | null) => ({
    "aria-invalid": why !== null,
    "aria-describedby": why === null ? undefined : `${id}-${field}`,
  });

  const directoryField = useRef<HTMLInputElement>(null);
  const nameField = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (refused === null) return;
    if (refused.about === "directory" || isOfFolder) directoryField.current?.focus();
    if (refused.about === "name") nameField.current?.focus();
  }, [refused, isOfFolder]);

  const submit = (event: SubmitEvent) => {
    event.preventDefault();
    if (!canStart) return;
    const checkedName = name.trim() === "" ? null : checkAgentName(name.trim());
    if (checkedName !== null && "problem" in checkedName) {
      setNameProblem(checkedName.problem);
      (directoryProblem === null ? nameField : directoryField).current?.focus();
      return;
    }
    const asked = {
      harness,
      ...(launcher === null ? {} : { launcher: launcher.name }),
      ...(launcher?.digest ? { launcherDigest: launcher.digest } : {}),
      cwd,
      project: project.project,
      ...(checkedName === null ? {} : { name: checkedName.name }),
    };
    if (remote?.launch) {
      start({ ...asked, ...remote.launch }, false);
      return;
    }
    const launch = {
      ...asked,
      ...startedAs(preset.key),
      ...(model === null ? {} : { model: model.id }),
      ...(effort === null ? {} : { effort }),
      ...(mode === null ? {} : { permissionMode: mode }),
      ...(continued === null ? {} : { session: continued.id }),
    };
    const own = isContinued ? null : ownEffort(startWith, model?.id ?? null);
    start(launch, (effort ?? own) !== null);
  };

  const aboutHere = [
    preset.title,
    modelName === null ? null : `model: ${modelName}`,
    effort === null ? null : `effort: ${effort}`,
    mode === null ? null : `permissions: ${modeName(harness, mode)}`,
    continued === null ? null : "past conversation",
    isUnchosen ? "no project yet" : cwd || "no directory yet",
  ];
  const aboutRemote = remote && [
    remote.tab === "new" && remote.model,
    remote.tab === "new" && remote.effort !== null && `effort: ${remote.effort}`,
    remote.tab === "new" ? remote.folder : (remote.session?.title ?? "no session yet"),
    isUnchosen && "no project yet",
  ];
  const summary = [name.trim() || defaultName, startWith.name, ...(aboutRemote ?? aboutHere)];
  return (
    <Dialog
      title="Start an agent"
      width="wide"
      keepsHeight
      isOpen={isOpen && !isAside}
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
                : remote === null
                  ? [
                      droppedMode(harness, pickedMode),
                      droppedModel(startWith, pickedModel, models),
                      dropped,
                    ]
                      .filter(Boolean)
                      .join(" ")
                  : remote.dropped}
            </p>
          </div>
          <Button
            type="submit"
            form={`${id}-form`}
            variant="attention"
            isPending={pending}
            isDisabled={!canStart}
          >
            {remote?.tab === "existing" && remote.isConnected ? "Open" : "Start"}
          </Button>
        </>
      }
    >
      <form id={`${id}-form`} className="start-agent" onSubmit={submit} onChange={forgetRefusal}>
        <ProjectField
          choices={projects}
          current={project.choice ?? (isUnchosen ? undefined : none)}
          isAsked={asksProject}
          isRemote={remote !== null}
          isDisabled={pending}
          onChoose={(choice) => {
            setTakesFocus(false);
            forgetRefusal();
            project.choose(choice);
          }}
        />
        <Problem
          id={`${id}-projects`}
          why={
            listed.status === "error"
              ? `Couldn't read your projects: ${listed.error.message}`
              : null
          }
        />
        {remote === null &&
          !isUnchosen &&
          (project.folder === undefined ? (
            <FolderField
              id={`${id}-directory`}
              label="Directory"
              ref={directoryField}
              autoFocus={takesFocus}
              value={directory}
              why={directoryProblem}
              isDisabled={pending}
              onType={(typed) => {
                setDirectory(typed);
                setLeftDirectory(false);
              }}
              onLeave={() => setLeftDirectory(true)}
              onPick={pickFolder}
            />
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
          ))}
        <StartWithField
          choices={harnesses}
          startWith={startWith}
          read={launchers}
          isDisabled={pending}
          onChoose={(chosen) => {
            forgetRefusal();
            setPickedStart(chosen);
          }}
        />
        {remote === null ? (
          <PresetField
            {...presetChoice}
            id={`${id}-preset`}
            isDisabled={pending}
            hasRead={hasRead}
            onRead={() => {
              setHasRead(true);
              onRead(isPreset(preset) ? preset.key : undefined);
            }}
          />
        ) : (
          <RemoteFields
            startWith={startWith}
            choice={remote}
            isDisabled={pending}
            labelOf={(agent) => labelOf(projects, agent)}
            onAgent={(agent) => {
              const go = navigateFromHere();
              onStarted(() => go({ name: "agent", id: agent }));
            }}
            onAskAgain={readLaunchersAgain}
          />
        )}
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
        {remote === null && (
          <MoreField
            startWith={startWith}
            models={models}
            model={model}
            mode={mode}
            cwd={cwd}
            gone={gone}
            continued={continued}
            isDisabled={pending}
            onModel={(chosen) => {
              forgetRefusal();
              setPickedModel(chosen === null ? null : { of: startWith, model: chosen });
            }}
            offered={offered}
            effort={effort}
            onEffort={(chosen) => {
              forgetRefusal();
              pick(chosen);
            }}
            onMode={setPickedMode}
            onContinue={(conversation) =>
              setPicked(conversation === null ? null : { of: lister, conversation })
            }
          />
        )}
        <Problem ref={showWhole} id={`${id}-start`} why={isOfFolder ? null : refusalFor(null)} />
      </form>
    </Dialog>
  );
}
