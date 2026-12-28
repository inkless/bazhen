import { currentBehind, fileStands } from "./history-entry.ts";
import { type Route, parseRoute } from "./routes.ts";

/** The file last open in an agent's Details, by its whole path in the notebook. */
export interface LastOpen {
  readonly file: string;
  /** The page's paths with the files whose links led to it, the last one last. */
  readonly openers: readonly string[];
}

/** By the agent's id. One whose Details were seen since without a file has none. */
const last = new Map<string, LastOpen>();

const isFileOf = (route: Route | undefined, id: string) =>
  route?.name === "agent" && route.id === id && route.file !== undefined;

function note() {
  const route = parseRoute(window.location.pathname);
  if (route?.name !== "agent") return;
  const { id, file } = route;
  if (file !== undefined) {
    const behind = currentBehind();
    const others = behind.findLastIndex((path) => !isFileOf(parseRoute(path), id));
    last.set(id, { file, openers: behind.slice(others + 1) });
  } else if (!fileStands("waits")) {
    last.delete(id);
  }
}

/** Remembers which file is open in each agent's Details as the page moves, until the returned stop. */
export function followOpenFiles(): () => void {
  note();
  window.addEventListener("popstate", note);
  return () => {
    window.removeEventListener("popstate", note);
    last.clear();
  };
}

export const openFiles = {
  /** The file that is open in the agent's Details, or is again once they are seen. */
  of: (id: string): LastOpen | undefined => last.get(id),
  /** The agents with one. */
  agents: (): readonly string[] => [...last.keys()],
  forget: (id: string): void => void last.delete(id),
};
