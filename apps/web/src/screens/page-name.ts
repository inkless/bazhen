import type { Route } from "../shell/routes.ts";
import { atName } from "../subjects/agent-name.tsx";
import { useFleet } from "../subjects/fleet.ts";

const NAMES: Readonly<Partial<Record<Route["name"], string>>> = {
  "needs-you": "Needs you",
  shell: "the shell",
  tasks: "Tasks",
  notebook: "Notebook",
  settings: "Settings",
  spending: "Spending",
};

/** What a task's page is called by the `id` in its address, which is short where the task has one. */
const namedBy = (id: string) => (id.startsWith("task_") ? "the task" : id);

/** A file's or a folder's own name, of its whole path. */
export const fileName = (path: string) => path.slice(path.lastIndexOf("/") + 1);

/** What a way back calls the page at `route`; null for one with no name to give, and for none. */
export function useNameOf(route: Route | undefined): string | null {
  const fleet = useFleet();
  if (route === undefined) return null;
  if (route.name === "task") return namedBy(route.id);
  if (route.name === "notebook-file" || route.name === "notebook-folder") {
    return fileName(route.path);
  }
  if (route.name === "agent") {
    const agents = fleet.status === "loading" ? undefined : fleet.data?.agents;
    return atName(agents?.find(({ id }) => id === route.id)?.name ?? "") || "the agent";
  }
  return NAMES[route.name] ?? null;
}
