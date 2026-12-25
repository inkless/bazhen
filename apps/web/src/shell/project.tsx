import { createContext, type ReactNode, use, useEffect, useMemo, useState } from "react";
import { useHost } from "../host/hooks.ts";
import { type AgentListRow, type Fleet, useFleet } from "../subjects/fleet.ts";
import { type SavedProject, useSavedProjects } from "../subjects/projects.ts";
import { type RoleBook, byPriority, useFreshRoles, useRoleBook } from "../subjects/roles.ts";
import { navigate, useRoute } from "./router.tsx";

/**
 * One project of one environment, with its live agents: those whose role has a higher priority
 * first, and equals in the fleet's order.
 */
export interface Project {
  readonly id: string;
  readonly name: string;
  readonly agents: readonly AgentListRow[];
  /** The id it is saved under, if the person saved it: its `id` too, until its agents have a group. */
  readonly savedId?: string;
  /** Its place in the person's order, from 1; only one they saved has any. */
  readonly place?: number;
}

export interface Projects {
  /**
   * Those the person saved, in the order they keep them in, then other names that live agents run
   * under, by name, then agents of no project, and the current one whether or not it is any of them.
   */
  readonly projects: readonly Project[];
  /** The one the rail shows; undefined until one is known. */
  readonly current: Project | undefined;
  /** Those the person saved, one just saved among them before the daemon lists it. */
  readonly saved: readonly SavedProject[];
  /** Whether `projects` is read, so that none there means there are none. */
  readonly isRead: boolean;
  /** Whether their agents are in order: not while the roles that order them are awaited. */
  readonly isOrdered: boolean;
  readonly pick: (project: Pick<Project, "id" | "name">) => void;
  /** Lists a project just saved, and makes it current. */
  readonly add: (project: SavedProject) => void;
}

/** The current project; its name is null while only this device's memory of it is known. */
interface Chosen {
  readonly id: string;
  readonly name: string | null;
  /** False for one shown only as the one kept may be among live agents that weren't read. */
  readonly kept: boolean;
  /** Whether it is only the first of those read before the saved ones, which come before it. */
  readonly early: boolean;
}

/** The agent the page is at, and whether its project is still to be made the current one. */
interface Opened {
  readonly agent: string | null;
  readonly due: boolean;
}

/** Where this device keeps the current project's id, which says neither its name nor its folder. */
const KEY = "bazhen.project";

const NONE: readonly Project[] = [];
const NONE_SAVED: readonly SavedProject[] = [];

/** What a project is called, as a launch may give it no name. */
export const projectName = (project: string) => (project === "" ? "No project" : project);

const projectsOf = (
  { groups, agents }: Fleet,
  saved: readonly SavedProject[],
  book: RoleBook,
): readonly Project[] => {
  const byId = new Map(agents.map((agent) => [agent.id, agent]));
  const live = groups.map(({ id, project, agentIds }) => {
    // The fleet may list a saved project's first agent before the saved ones say its group, and
    // cuts a long name.
    const place = saved.findIndex(({ groupId, name }) =>
      groupId === undefined ? name === project : groupId === id,
    );
    const one: Project = {
      id,
      name: projectName(project),
      agents: byPriority(
        agentIds.flatMap((agent) => byId.get(agent) ?? []),
        book,
      ),
    };
    return { one, place, isNamed: project !== "" };
  });
  const others = live.filter(({ place }) => place === -1);
  return [
    ...saved.flatMap(({ id, name, groupId }, at): Project[] => {
      const mine = live.filter(({ place }) => place === at).map(({ one }) => one);
      const all = mine.length === 0 ? [{ id: groupId ?? id, name, agents: [] }] : mine;
      return all.map((one) => ({ ...one, savedId: id, place: at + 1 }));
    }),
    ...others.filter(({ isNamed }) => isNamed).map(({ one }) => one),
    ...others.filter(({ isNamed }) => !isNamed).map(({ one }) => one),
  ];
};

/** Whether `project` is the one of `id`, its saved id if it was read before it had a group. */
export const hasId = (project: Project, id: string) => project.id === id || project.savedId === id;

const withId = (projects: readonly Project[], id: string | undefined) =>
  id === undefined ? undefined : projects.find((project) => hasId(project, id));

/** How long the first list waits for the roles that order it, so that it needn't move at once. */
const ROLES_WAIT_MS = 1000;

/** Whether agents are in order: once the roles are read or can't be, or have been waited for. */
function useOrdered(isFleetRead: boolean): boolean {
  const { status } = useFreshRoles(useHost().onShown);
  const [isOrdered, setOrdered] = useState(false);
  if (!isOrdered && status !== "loading") setOrdered(true);
  const isWaiting = isFleetRead && !isOrdered;
  useEffect(() => {
    if (!isWaiting) return undefined;
    const timer = setTimeout(() => setOrdered(true), ROLES_WAIT_MS);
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
 * Makes a project current, the same from wherever the person picks it. Where `opensAgent`, a pick
 * on the page of another project's agent opens the picked project's first one in its place.
 */
export function useSwitchProject(opensAgent: boolean): (project: Project) => void {
  const { pick } = useProjects();
  const route = useRoute();
  return ({ id, name, agents }) => {
    pick({ id, name });
    const [first] = agents;
    if (!opensAgent || route?.name !== "agent" || first === undefined) return;
    if (agents.every((agent) => agent.id !== route.id)) navigate({ name: "agent", id: first.id });
  };
}

/**
 * Keeps one project current for everything under it. Opening a live agent makes its project
 * current, once a move, so one picked after stays picked. Otherwise it is the one this device had
 * last, or the list's first with an agent, which then stays though the order changes or its agents
 * end.
 * The device keeps it, but for a first one shown while the last may be among agents not read.
 */
export function ProjectsProvider({ children }: { children: ReactNode }) {
  const { storage } = useHost();
  const live = useFleet();
  const fleet = live.status === "loading" ? undefined : live.data;
  const isOrdered = useOrdered(fleet !== undefined);
  const book = useRoleBook();
  const saved = useSavedProjects();
  const isSavedRead = saved.status !== "loading";
  const isRead = fleet !== undefined && isSavedRead;
  const read = (isSavedRead ? saved.data : undefined) ?? NONE_SAVED;
  /** The one saved here last, until the daemon lists it. */
  const [made, setMade] = useState<SavedProject | null>(null);
  if (made !== null && read.some(({ id }) => id === made.id)) setMade(null);
  const kept = useMemo(() => (made === null ? read : [...read, made]), [read, made]);
  const listed = useMemo(
    () => (fleet === undefined ? NONE : projectsOf(fleet, kept, book)),
    [fleet, kept, book],
  );
  const route = useRoute();
  const agent = route?.name === "agent" ? route.id : null;

  const [opened, setOpened] = useState<Opened>({ agent: null, due: false });
  const [chosen, setChosen] = useState<Chosen | null>(() => {
    const id = storage.read(KEY);
    return id === null ? null : { id, name: null, kept: true, early: false };
  });

  const due = opened.agent === agent ? opened.due : agent !== null;
  const followed = due
    ? listed.find((one) => one.agents.some(({ id }) => id === agent))
    : undefined;
  if (opened.agent !== agent || followed !== undefined) {
    setOpened({ agent, due: due && followed === undefined });
  }
  const isFresh = chosen === null || (chosen.early && isSavedRead);
  const known = isFresh ? undefined : withId(listed, chosen.id);
  // The one this device had last may be a saved one with no agents.
  const mayTakeFirst = isFresh || (chosen.name === null && isSavedRead);
  const first = listed.find(({ agents }) => agents.length > 0) ?? listed[0];
  const next = followed ?? known ?? (mayTakeFirst ? first : undefined);
  const whole = fleet?.agents.length === fleet?.liveCount;
  const isKept = followed !== undefined || isFresh || (known === undefined ? whole : chosen.kept);
  const isEarly = followed === undefined && !isSavedRead && (isFresh || chosen.early);
  if (
    next !== undefined &&
    (next.id !== chosen?.id ||
      next.name !== chosen.name ||
      isKept !== chosen.kept ||
      isEarly !== chosen.early)
  ) {
    setChosen({ id: next.id, name: next.name, kept: isKept, early: isEarly });
  }

  const id = chosen?.name == null || !chosen.kept ? null : chosen.id;
  useEffect(() => {
    if (id !== null) storage.write(KEY, id);
  }, [storage, id]);

  const value = useMemo((): Projects => {
    const pick = ({ id: picked, name }: Pick<Project, "id" | "name">) => {
      setChosen({ id: picked, name, kept: true, early: false });
      setOpened((was) => ({ ...was, due: false }));
    };
    const add = (project: SavedProject) => {
      setMade(project);
      pick(project);
    };
    const same = { saved: kept, isRead, isOrdered, pick, add };
    if (chosen === null || chosen.name === null) {
      return { ...same, projects: listed, current: undefined };
    }
    const current = withId(listed, chosen.id);
    if (current !== undefined) return { ...same, projects: listed, current };
    const emptied: Project = { id: chosen.id, name: chosen.name, agents: [] };
    return { ...same, projects: [...listed, emptied], current: emptied };
  }, [listed, kept, chosen, isRead, isOrdered]);

  return <ProjectsContext value={value}>{children}</ProjectsContext>;
}
