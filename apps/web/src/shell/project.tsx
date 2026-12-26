import { createContext, type ReactNode, use, useEffect, useMemo, useState } from "react";
import { useHost } from "../host/hooks.ts";
import { type AgentListRow, type Fleet, useFleet } from "../subjects/fleet.ts";
import { type ProjectRow, useProjectRows } from "../subjects/projects.ts";
import {
  type PresetBook,
  byPriority,
  useFreshPresets,
  usePresetBook,
} from "../subjects/presets.ts";
import { navigate, useRoute } from "./router.tsx";

/**
 * A project the person made, or No project, with its live agents: those whose preset has a higher
 * priority first, and equals in the fleet's order.
 */
export interface Project {
  readonly id: string;
  readonly name: string;
  /** Where its agents start; empty for No project. */
  readonly folder: string;
  /** Whether it is No project, which holds the agents that are in none of the others. */
  readonly isNone: boolean;
  /** Its place in the person's order, from 1. */
  readonly place: number;
  readonly agents: readonly AgentListRow[];
}

export interface Projects {
  /**
   * The person's projects and No project, in the order they keep them in, one just made among them
   * before the daemon lists it. Where they can't be read, No project alone, with every agent.
   */
  readonly projects: readonly Project[];
  /** The one the rail shows; undefined until they are read. */
  readonly current: Project | undefined;
  /** Whether `projects` is read, so that none there means there are none. */
  readonly isRead: boolean;
  /** Whether their agents are in order: not while the presets that order them are awaited. */
  readonly isOrdered: boolean;
  readonly pick: (project: Pick<Project, "id">) => void;
  /** Lists a project just made, and makes it current. */
  readonly add: (project: ProjectRow) => void;
}

/** The agent the page is at, and whether its project is still to be made the current one. */
interface Opened {
  readonly agent: string | null;
  readonly due: boolean;
}

/** Where this device keeps the current project's id, which says neither its name nor its folder. */
const KEY = "bazhen.project";

const NONE: readonly Project[] = [];
const NO_ROWS: readonly ProjectRow[] = [];

/** No project as the daemon lists it, for when it can't be read. */
const NO_PROJECT: ProjectRow = {
  id: "proj_01900000000070008000000000000000",
  name: "",
  folder: "",
};

/** What a project is called on screen, as No project's own name is empty. */
export const projectName = (name: string) => (name === "" ? "No project" : name);

/**
 * The one of `projects` that an agent or a task labelled `label` is in: the project of that name in
 * any case, and else No project, as a label outlives its project.
 */
export const projectOf = <P extends Pick<Project, "name" | "isNone">>(
  projects: readonly P[],
  label: string | null,
): P | undefined =>
  projects.find(({ name, isNone }) => !isNone && name.toLowerCase() === label?.toLowerCase()) ??
  projects.find(({ isNone }) => isNone);

/** `rows` with `made` where the daemon will list it: last, but before No project where that is. */
function withMade(rows: readonly ProjectRow[], made: ProjectRow | null): readonly ProjectRow[] {
  if (made === null) return rows;
  const at = rows.at(-1)?.name === "" ? rows.length - 1 : rows.length;
  return rows.toSpliced(at, 0, made);
}

function projectsOf(
  { groups, agents }: Fleet,
  rows: readonly ProjectRow[],
  book: PresetBook,
): readonly Project[] {
  const all = rows.some(({ name }) => name === "") ? rows : [...rows, NO_PROJECT];
  const listed = all.map(({ id, name, folder }, at) => ({
    id,
    name: projectName(name),
    folder,
    isNone: name === "",
    place: at + 1,
  }));
  const byId = new Map(agents.map((agent) => [agent.id, agent]));
  const byProject = Map.groupBy(groups, ({ project }) => projectOf(listed, project)?.id);
  return listed.map((project) => ({
    ...project,
    agents: byPriority(
      (byProject.get(project.id) ?? []).flatMap(({ agentIds }) =>
        agentIds.flatMap((agent) => byId.get(agent) ?? []),
      ),
      book,
    ),
  }));
}

/** How long the first list waits for the presets that order it, so that it needn't move at once. */
const PRESETS_WAIT_MS = 1000;

/** Whether agents are in order: once the presets are read or can't be, or have been waited for. */
function useOrdered(isFleetRead: boolean): boolean {
  const { status } = useFreshPresets(useHost().onShown);
  const [isOrdered, setOrdered] = useState(false);
  if (!isOrdered && status !== "loading") setOrdered(true);
  const isWaiting = isFleetRead && !isOrdered;
  useEffect(() => {
    if (!isWaiting) return undefined;
    const timer = setTimeout(() => setOrdered(true), PRESETS_WAIT_MS);
    return () => clearTimeout(timer);
  }, [isWaiting]);
  return isOrdered;
}

const ProjectsContext = createContext<Projects | null>(null);

export function useProjects(): Projects {
  const projects = use(ProjectsContext);
  if (projects === null) throw new Error("useProjects was used outside a ProjectsProvider");
  return projects;
}

/**
 * The name of the project a label is, or null for one that is no project, as after the project was
 * forgotten, and for every one where they can't be read, as the rail then has all agents under No
 * project. Until they are read, and outside a provider, the label itself.
 */
export function useProjectName(): (label: string | null) => string | null {
  const read = use(ProjectsContext);
  return (label) => {
    if (label === null || label === "") return null;
    const project = read?.isRead === true ? projectOf(read.projects, label) : undefined;
    if (project === undefined) return label;
    return project.isNone ? null : project.name;
  };
}

/**
 * Makes a project current, the same from wherever the person picks it. Where `opensAgent`, a pick
 * on the page of another project's agent opens the picked project's first one in its place.
 */
export function useSwitchProject(opensAgent: boolean): (project: Project) => void {
  const { pick } = useProjects();
  const route = useRoute();
  return ({ id, agents }) => {
    pick({ id });
    const [first] = agents;
    if (!opensAgent || route?.name !== "agent" || first === undefined) return;
    if (agents.every((agent) => agent.id !== route.id)) navigate({ name: "agent", id: first.id });
  };
}

/**
 * Keeps one project current for everything under it. Opening a live agent makes its project
 * current, once a move, so one picked after stays picked. Otherwise it is the one this device had
 * last, or the list's first with an agent, which then stays though the order changes or its agents
 * end. The device keeps it, but for one shown while the projects can't be read.
 */
export function ProjectsProvider({ children }: { children: ReactNode }) {
  const { storage } = useHost();
  const live = useFleet();
  const fleet = live.status === "loading" ? undefined : live.data;
  const isOrdered = useOrdered(fleet !== undefined);
  const book = usePresetBook();
  const stored = useProjectRows();
  const read = stored.status === "loading" ? undefined : stored.data;
  const isRead = fleet !== undefined && stored.status !== "loading";
  /** The one made here last, until the daemon lists it. */
  const [made, setMade] = useState<ProjectRow | null>(null);
  if (made !== null && read?.some(({ id }) => id === made.id)) setMade(null);
  const projects = useMemo(
    () =>
      fleet === undefined || !isRead
        ? NONE
        : projectsOf(fleet, withMade(read ?? NO_ROWS, made), book),
    [fleet, isRead, read, made, book],
  );
  const route = useRoute();
  const agent = route?.name === "agent" ? route.id : null;
  const [opened, setOpened] = useState<Opened>({ agent: null, due: false });
  const [chosen, setChosen] = useState(() => storage.read(KEY));

  const due = opened.agent === agent ? opened.due : agent !== null;
  const followed = due
    ? projects.find(({ agents }) => agents.some(({ id }) => id === agent))
    : undefined;
  const current =
    followed ??
    projects.find(({ id }) => id === chosen) ??
    projects.find(({ agents }) => agents.length > 0) ??
    projects[0];
  /** Whether what is current is the person's, and not all there is to show without their projects. */
  const isSure = isRead && read !== undefined;
  const isFollowed = isSure && followed !== undefined;
  if (opened.agent !== agent || isFollowed) setOpened({ agent, due: due && !isFollowed });
  if (isSure && current !== undefined && current.id !== chosen) setChosen(current.id);
  useEffect(() => {
    if (isSure && chosen !== null) storage.write(KEY, chosen);
  }, [storage, isSure, chosen]);

  const value = useMemo((): Projects => {
    const pick = ({ id }: Pick<Project, "id">) => {
      setChosen(id);
      setOpened((was) => ({ ...was, due: false }));
    };
    const add = (project: ProjectRow) => {
      setMade(project);
      pick(project);
    };
    return { projects, current, isRead, isOrdered, pick, add };
  }, [projects, current, isRead, isOrdered]);

  return <ProjectsContext value={value}>{children}</ProjectsContext>;
}
