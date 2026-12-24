import type { NameOrNone } from "@bazhen/protocol/web";
import { useEffect, useState } from "react";
import type { Project } from "../../shell/project.tsx";
import { useLaunchActions } from "../../subjects/launch.ts";
import type { SavedProject } from "../../subjects/projects.ts";
import { failureOf } from "../needs-you/NeedRowView.tsx";
import type { ProjectChoice } from "./ProjectField.tsx";

/** The choice of no project, whose id no project has. */
export const SOLO: ProjectChoice = {
  id: "",
  name: "Solo",
  note: "No project: pick a directory",
};

/** The choice of a project to be made, whose id no project has. */
const NEW: ProjectChoice = {
  id: "new",
  name: "New project",
  note: "Name it and pick its folder",
  isNew: true,
};

const agentsNote = ({ agents }: Project) =>
  `${agents.length} agent${agents.length === 1 ? "" : "s"}`;

/** A project the person didn't save. */
function unsavedChoice(project: Project): ProjectChoice {
  const { id, name, agents } = project;
  // Its whole name, which a start has to give, is read from an agent of it.
  return agents.length === 0
    ? { id, name, project, isOff: true, note: "No live agent, so none can be started in it" }
    : { id, name, project, note: agentsNote(project) };
}

/**
 * What may be chosen: Solo, a new project, then the projects by name, each once: those `saved`, and the others
 * with live agents. One that can't be started in is off.
 */
export function choicesOf(
  projects: readonly Project[],
  saved: readonly SavedProject[],
): readonly ProjectChoice[] {
  const groups = new Set(saved.map(({ groupId }) => groupId));
  const kept = saved.map((one): ProjectChoice => {
    const project = projects.find(({ id }) => id === one.groupId);
    const note =
      project === undefined || project.agents.length === 0
        ? "No agents running"
        : agentsNote(project);
    return { id: one.id, name: one.name, saved: one, note, ...(project && { project }) };
  });
  const others = projects
    // A launch can't give an empty name, so Solo is the choice for the agents of none.
    .filter(({ id, agents }) => !groups.has(id) && agents[0]?.project !== "")
    .map(unsavedChoice);
  return [SOLO, NEW, ...[...kept, ...others].toSorted((a, b) => a.name.localeCompare(b.name))];
}

/** The id `chosen` has in `choices`, where a project saved since it was chosen has another. */
export const currentIn = (choices: readonly ProjectChoice[], chosen: ProjectChoice) =>
  choices.find(
    ({ id, project }) => id === chosen.id || (project && project.id === chosen.project?.id),
  )?.id ?? chosen.id;

/** What is chosen: a project's whole name and folder once read, or why it can't be started in. */
interface Chosen {
  readonly choice: ProjectChoice;
  readonly status: "reading" | "ready" | "failed";
  /** What a start gives as its project; none for a new one, whose name is still being typed. */
  readonly project?: NameOrNone;
  /** The folders its agents are in, to offer where the start's isn't known; none but for a project not saved. */
  readonly folders?: readonly string[];
  /** Where it starts, if that is known and the person hasn't asked for another. */
  readonly folder?: string | undefined;
  readonly why?: string;
}

/** Solo is ready at once: a start in it asks for no project, or it would get its folder's name. */
const IN_NONE: Chosen = { choice: SOLO, status: "ready", project: { none: true } };

/** What is known of `choice` as it is made: one saved says its name and folder, and another is read. */
function chosenAs(choice: ProjectChoice): Chosen {
  if (choice.saved !== undefined) {
    const { name, folder } = choice.saved;
    return { choice, status: "ready", project: name, folder };
  }
  if (choice.project !== undefined) return { choice, status: "reading" };
  return choice.isNew === true ? { choice, status: "ready" } : IN_NONE;
}

/** The choice of `project` in `choices`, or Solo where it isn't one that can be made. */
export const choiceOf = (choices: readonly ProjectChoice[], project: Project | undefined) =>
  choices.find(
    (one) =>
      project !== undefined &&
      one.isOff !== true &&
      (one.project?.id ?? one.saved?.groupId) === project.id,
  ) ?? SOLO;

/** The project chosen, `first` until the person chooses, read only while `isWanted`. */
export function useProjectChoice(first: ProjectChoice, isWanted: boolean) {
  const actions = useLaunchActions();
  const [chosen, setChosen] = useState(() => chosenAs(first));
  const agents = chosen.status === "reading" ? chosen.choice.project?.agents : undefined;
  useEffect(() => {
    if (agents === undefined || !isWanted) return undefined;
    const reading = new AbortController();
    const { signal } = reading;
    /** Settles this choice's read, unless another choice has been made since. */
    const land = (found: Omit<Chosen, "choice">) => {
      if (!signal.aborted) setChosen(({ choice }) => ({ choice, ...found }));
    };
    actions
      .projectOf(
        agents.map(({ id }) => id),
        signal,
      )
      .then(
        ({ name, folder, folders }) =>
          land(
            name === null
              ? { status: "failed", why: "Its name is too long to start an agent in." }
              : { status: "ready", project: name, folders, folder: folder ?? undefined },
          ),
        (error: unknown) =>
          land({ status: "failed", why: `Couldn't read its name: ${failureOf(error)}` }),
      );
    return () => reading.abort();
  }, [actions, agents, isWanted]);
  /** Lets the person give another folder than the project's. */
  const forgetFolder = () => setChosen((now) => ({ ...now, folder: undefined }));
  return {
    ...chosen,
    isSolo: chosen.choice.id === SOLO.id,
    isNew: chosen.choice.isNew === true,
    choose: (choice: ProjectChoice) => setChosen(chosenAs(choice)),
    forgetFolder,
  };
}
