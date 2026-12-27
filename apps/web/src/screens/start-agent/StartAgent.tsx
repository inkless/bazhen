import type {
  HarnessId,
  HarnessModel,
  PermissionMode,
  PresetDefinition,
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
import { AgentLabel, atName } from "../../subjects/agent-name.tsx";
import {
  type AgentLaunch,
  mayBeDone,
  useStartPreview,
  useLaunchActions,
} from "../../subjects/launch.ts";
import { type ModelLists, useModelLists } from "../../subjects/models.ts";
import type { Conversation } from "../../subjects/conversations.ts";
import { type ReadLaunchers, useLaunchers } from "../../subjects/launchers.ts";
import { useProjectRows } from "../../subjects/projects.ts";
import { refusalOf } from "../../subjects/refusal.ts";
import { usePresets } from "../../subjects/presets.ts";
import { useLastRoom } from "../../terminal/last-room.ts";
import { harnessName, MAY_WAIT_FOR_SIGN_IN } from "../agent/agent.ts";
import { CommandOf } from "../agent/LauncherWords.tsx";
import { checkAgentName } from "../agent/RenameAgent.tsx";
import { PresetIcon } from "../fleet/PresetIcon.tsx";
import { failureOf } from "../needs-you/NeedRowView.tsx";
import { useKeyOf } from "../request-key.ts";
import { FolderField, Problem, showWhole } from "./fields.tsx";
import { modelLabel } from "./ModelField.tsx";
import { modeName, MoreField } from "./MoreField.tsx";
import { useProjectChoice } from "./project-choice.ts";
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
  return <StartForm key={opening.count} isOpen={isOpen} {...starting} />;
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
 * conflicts, and once the name is checked only the folder can be invalid, or a project that has
 * gone, which the refusal then says by name, under the folder. Or the preset or launcher, if one is asked for and has gone since it was read, so then it is said of the start as a whole.
 */
function aboutOf(error: unknown, launch: AgentLaunch): About {
  const { code } = refusalOf(error);
  if (code === "invalid_request") {
    return launch.preset === undefined && launch.launcher === undefined ? "directory" : null;
  }
  return code === "conflict" && launch.name !== undefined ? "name" : null;
}

interface StartEvents extends Pick<Starting, "onStarted"> {
  /** The launch is refused as what it names has gone, and it names a conversation. */
  readonly onGone: () => void;
  /** The launch is refused as its launcher isn't as the person was shown it. */
  readonly onLauncherChanged: () => void;
}

/**
 * Asks for the launch, one at a time, at the room the page last had for a terminal, and opens the
 * new agent's page.
 */
function useStart({ onStarted, onGone, onLauncherChanged }: StartEvents) {
  const actions = useLaunchActions();
  const lastRoom = useLastRoom();
  const { show } = useToast();
  const [pending, setPending] = useState(false);
  const [refused, setRefused] = useState<Refused | null>(null);
  const launches = useKeyOf(() => actions.newKey());
  /** Says the agent of `id` started, by the name asked for, or else by the one it was given. */
  const announce = async (id: string, asked: string | undefined) => {
    const name = asked ?? (await actions.nameOf(id).catch(() => null));
    show(<>Started {name === null ? "an agent" : <AgentLabel label={atName(name)} />}.</>);
  };
  const start = (launch: AgentLaunch) => {
    if (pending) return;
    const go = navigateFromHere();
    setPending(true);
    setRefused(null);
    // Without its size, so a try again from a window resized since is the same launch.
    const key = launches.keyOf(launch);
    actions.launch({ ...launch, ...lastRoom() }, key).then(
      (id) => {
        onStarted(() => go({ name: "agent", id }));
        void announce(id, launch.name);
      },
      (error: unknown) => {
        if (!mayBeDone(error)) launches.settle();
        setRefused({ why: failureOf(error), about: aboutOf(error, launch) });
        const { code } = refusalOf(error);
        if (code === "not_found" && launch.session !== undefined) onGone();
        if (code === "launcher_changed") onLauncherChanged();
        setPending(false);
      },
    );
  };
  return { start, pending, refused, forgetRefusal: () => setRefused(null) };
}

/** The choice of no preset, which no preset's key can be. */
const PLAIN: Pick<PresetDefinition, "key" | "title" | "description" | "icon" | "color"> = {
  key: "",
  title: "Plain",
  description: "No preset, and no instructions from Bazhen. For a quick question or another repo.",
  icon: null,
  color: null,
};

/** The preset picked, or else Plain, which also stands in for one that has gone. */
function usePresetChoice(isOpen: boolean) {
  const { read, readAgain } = usePresets(isOpen);
  const [picked, pick] = useState(PLAIN.key);
  const presets = [PLAIN, ...(read.status === "ready" ? read.presets : [])];
  const preset = presets.find((one) => one.key === picked) ?? PLAIN;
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

/** Scrolls `list` alone, and no further than it takes to show the preset of `key` whole. */
function showPreset(list: HTMLElement, key: string) {
  const input = [...list.querySelectorAll("input")].find(({ value }) => value === key);
  const row = input?.closest("label");
  if (row == null) return;
  const [shown, wanted] = [list.getBoundingClientRect(), row.getBoundingClientRect()];
  // Its edge is seen whole with the room above and below it that it has at its side.
  const room = wanted.left - shown.left;
  const [above, below] = [shown.top + room - wanted.top, wanted.bottom + room - shown.bottom];
  if (above > 0) list.scrollTop -= above;
  else if (below > 0) list.scrollTop += below;
}

/** The preset list's ref, which keeps the preset of `key` in view as it is chosen and as the list shrinks. */
function useCheckedInView(key: string) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const list = ref.current;
    if (list === null) return undefined;
    // It reports once as it starts, which shows the preset just chosen.
    const observer = new ResizeObserver(() => showPreset(list, key));
    observer.observe(list);
    return () => observer.disconnect();
  }, [key]);
  return ref;
}

function PresetField({ id, isDisabled, hasRead, onRead, ...choice }: PresetFieldProps) {
  const { presets, preset, isReading, why, pick, readAgain } = choice;
  const list = useCheckedInView(preset.key);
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
            {preset.key === PLAIN.key ? "Read what presets say" : "Read what this preset says"}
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

interface HarnessFieldProps {
  readonly choices: readonly StartWith[];
  readonly startWith: StartWith;
  readonly read: ReadLaunchers;
  readonly isDisabled: boolean;
  readonly onChoose: (startWith: StartWith) => void;
}

/** What a start through a launcher runs, and whether that changed since a person last started it. */
function LauncherHint({ startWith: { harness, launcher, problem } }: { startWith: StartWith }) {
  if (launcher === null || problem !== null) return null;
  return (
    <>
      {harnessName(harness)}, started with <CommandOf launcher={launcher} />.
      {launcher.started === "changed" && " The launcher has changed since you last started it."}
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

function StartForm({
  isOpen,
  onOpenChange,
  onStarted,
  onRead,
  isAside,
  project: startsIn,
}: Starting) {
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
  const { start, pending, refused, forgetRefusal } = useStart({
    onStarted,
    onGone: () => {
      setPicked(null);
      setGone((times) => times + 1);
    },
    onLauncherChanged: readLaunchersAgain,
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
  const project = useProjectChoice(startsIn ?? projects.find(({ isNone }) => isNone));
  const cwd = project.folder ?? directory.trim();
  /** Whether Directory takes focus as it is drawn: not when it is back for another project. */
  const [takesFocus, setTakesFocus] = useState(project.isNone);
  const presetChoice = usePresetChoice(isOpen);
  /** Whether the person went to read what a preset says, so focus comes back to where they went. */
  const [hasRead, setHasRead] = useState(false);
  const { preset } = presetChoice;
  const isUsable = startWith.problem === null;
  const canStart = cwd !== "" && isUsable;
  const preview = useStartPreview(isOpen ? cwd : "", project.project);
  const defaultName = preview.name;
  /** Each harness has conversations of its own in each folder, so one picked holds there alone. */
  const lister = `${harness} ${cwd}`;
  const continued = picked?.of === lister ? picked.conversation : null;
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
      ...(preset.key === PLAIN.key ? { instructions: "none" as const } : { preset: preset.key }),
      ...(model === null ? {} : { model: model.id }),
      ...(mode === null ? {} : { permissionMode: mode }),
      ...(continued === null ? {} : { session: continued.id }),
      ...(checkedName === null ? {} : { name: checkedName.name }),
    };
    start(asked);
  };

  const summary = [
    name.trim() || defaultName,
    startWith.name,
    preset.title,
    model === null ? null : `model: ${modelLabel(model, modelsOf(startWith, models))}`,
    mode === null ? null : `permissions: ${modeName(harness, mode)}`,
    continued === null ? null : "past conversation",
    cwd || "no directory yet",
  ];
  return (
    <Dialog
      title="Start an agent"
      width="wide"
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
                : [droppedMode(harness, pickedMode), droppedModel(startWith, pickedModel, models)]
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
          choices={projects}
          current={project.choice ?? projects.find(({ isNone }) => isNone)}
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
        {project.folder === undefined ? (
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
        )}
        <HarnessField
          choices={harnesses}
          startWith={startWith}
          read={launchers}
          isDisabled={pending}
          onChoose={setPickedStart}
        />
        <PresetField
          {...presetChoice}
          id={`${id}-preset`}
          isDisabled={pending}
          hasRead={hasRead}
          onRead={() => {
            setHasRead(true);
            onRead(preset.key === PLAIN.key ? undefined : preset.key);
          }}
        />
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
        <Problem ref={showWhole} id={`${id}-start`} why={isOfFolder ? null : refusalFor(null)} />
      </form>
    </Dialog>
  );
}
