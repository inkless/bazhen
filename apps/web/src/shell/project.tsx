import { createContext, type ReactNode, use, useEffect, useMemo, useState } from "react";
import { useHost } from "../host/hooks.ts";
import { type AgentListRow, type Fleet, useFleet } from "../subjects/fleet.ts";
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
}

export interface Projects {
  /** Those with a live agent, in the fleet's order, and the current one even with none. */
  readonly projects: readonly Project[];
  /** The one the rail shows; undefined until one is known. */
  readonly current: Project | undefined;
  /** Whether their agents are in order: not while the roles that order them are awaited. */
  readonly isOrdered: boolean;
  readonly pick: (id: string) => void;
}

/** The current project; its name is null while only this device's memory of it is known. */
interface Chosen {
  readonly id: string;
  readonly name: string | null;
  /** False for one shown only as the one kept may be among live agents that weren't read. */
  readonly kept: boolean;
}

/** The agent the page is at, and whether its project is still to be made the current one. */
interface Opened {
  readonly agent: string | null;
  readonly due: boolean;
}

/** Where this device keeps the current project's id, which says neither its name nor its folder. */
const KEY = "bazhen.project";

const NONE: readonly Project[] = [];

/** What a project is called, as a launch may give it no name. */
export const projectName = (project: string) => (project === "" ? "No project" : project);

const projectsOf = ({ groups, agents }: Fleet, book: RoleBook): readonly Project[] => {
  const byId = new Map(agents.map((agent) => [agent.id, agent]));
  return groups.map(({ id, project, agentIds }) => ({
    id,
    name: projectName(project),
    agents: byPriority(
      agentIds.flatMap((agent) => byId.get(agent) ?? []),
      book,
    ),
  }));
};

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
  return ({ id, agents }) => {
    pick(id);
    const [first] = agents;
    if (!opensAgent || route?.name !== "agent" || first === undefined) return;
    if (agents.every((agent) => agent.id !== route.id)) navigate({ name: "agent", id: first.id });
  };
}

/**
 * Keeps one project current for everything under it. Opening a live agent makes its project
 * current, once a move, so one picked after stays picked. Otherwise it is the one this device had
 * last, or the fleet's first, which then stays though the fleet's order changes or its agents end.
 * The device keeps it, but for a first one shown while the last may be among agents not read.
 */
export function ProjectsProvider({ children }: { children: ReactNode }) {
  const { storage } = useHost();
  const live = useFleet();
  const fleet = live.status === "loading" ? undefined : live.data;
  const isOrdered = useOrdered(fleet !== undefined);
  const book = useRoleBook();
  const listed = useMemo(
    () => (fleet === undefined ? NONE : projectsOf(fleet, book)),
    [fleet, book],
  );
  const route = useRoute();
  const agent = route?.name === "agent" ? route.id : null;

  const [opened, setOpened] = useState<Opened>({ agent: null, due: false });
  const [chosen, setChosen] = useState<Chosen | null>(() => {
    const id = storage.read(KEY);
    return id === null ? null : { id, name: null, kept: true };
  });

  const due = opened.agent === agent ? opened.due : agent !== null;
  const followed = due
    ? listed.find((one) => one.agents.some(({ id }) => id === agent))
    : undefined;
  if (opened.agent !== agent || followed !== undefined) {
    setOpened({ agent, due: due && followed === undefined });
  }
  const known = listed.find(({ id }) => id === chosen?.id);
  const next = followed ?? known ?? (chosen?.name == null ? listed[0] : undefined);
  const whole = fleet?.agents.length === fleet?.liveCount;
  const kept =
    followed !== undefined || chosen === null || (known === undefined ? whole : chosen.kept);
  if (
    next !== undefined &&
    (next.id !== chosen?.id || next.name !== chosen.name || kept !== chosen.kept)
  ) {
    setChosen({ id: next.id, name: next.name, kept });
  }

  const id = chosen?.name == null || !chosen.kept ? null : chosen.id;
  useEffect(() => {
    if (id !== null) storage.write(KEY, id);
  }, [storage, id]);

  const value = useMemo((): Projects => {
    const pick = (picked: string) => {
      const project = listed.find((one) => one.id === picked);
      if (project === undefined) return;
      setChosen({ id: project.id, name: project.name, kept: true });
      setOpened((was) => ({ ...was, due: false }));
    };
    if (chosen === null || chosen.name === null) {
      return { projects: listed, current: undefined, isOrdered, pick };
    }
    const current = listed.find((one) => one.id === chosen.id);
    if (current !== undefined) return { projects: listed, current, isOrdered, pick };
    const emptied: Project = { id: chosen.id, name: chosen.name, agents: [] };
    return { projects: [...listed, emptied], current: emptied, isOrdered, pick };
  }, [listed, chosen, isOrdered]);

  return <ProjectsContext value={value}>{children}</ProjectsContext>;
}
