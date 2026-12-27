import { type RefObject, useEffect, useRef } from "react";
import { useShells } from "../../subjects/shells.ts";
import { useProjects } from "../project.tsx";
import { navigate, useRoute } from "../router.tsx";
import { type Route, withoutFile } from "../routes.ts";
import { focusHere } from "../terminal-focus.ts";

/** As many of the newest shells as the rail asks for first, so the page holds them once. */
const SHELLS = 100;

/** The states of a shell with a terminal to type in, or about to have one. */
const RUNS: ReadonlySet<string> = new Set(["creating", "running"]);

const hasTerminal = (route: Route | undefined): route is Route =>
  route?.name === "agent" || route?.name === "shell";

/**
 * What goes back to the terminal: focus goes to the one on the page, or the page to the agent or
 * shell last shown, and focus to its terminal once drawn. `show` brings the page's screen to the
 * front where a window shows one region at a time. It answers whether there was one to go to: an
 * agent or shell that has ended since, or isn't known to be live, is not, and the page stays put.
 */
export function useBackToTerminal(show: () => void): () => boolean {
  const route = useRoute();
  const { projects } = useProjects();
  const shells = useShells(SHELLS);
  const last = useRef<Route | null>(null);
  useEffect(() => {
    if (hasTerminal(route)) last.current = withoutFile(route);
  }, [route]);
  const isLive = (to: Route) => {
    if (to.name === "agent") return projects.some((p) => p.agents.some(({ id }) => id === to.id));
    const open = shells.status === "loading" ? undefined : shells.data?.shells;
    return (
      to.name === "shell" && open?.some(({ id, state }) => id === to.id && RUNS.has(state)) === true
    );
  };
  return () => {
    const to = hasTerminal(route) ? route : last.current;
    if (to === null || (to !== route && !isLive(to))) return false;
    show();
    // `show` may have closed the file `route` has open, which going there again would open.
    if (to === route) focusHere(to);
    else navigate(to);
    return true;
  };
}

/** Whether an Escape is being pressed right now, for what a closing overlay says only as closed. */
export function useEscaping(): RefObject<boolean> {
  const escaping = useRef(false);
  useEffect(() => {
    const down = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      escaping.current = true;
      setTimeout(() => {
        escaping.current = false;
      });
    };
    window.addEventListener("keydown", down, { capture: true });
    return () => window.removeEventListener("keydown", down, { capture: true });
  }, []);
  return escaping;
}
