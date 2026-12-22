import { type RefObject, useEffect, useRef } from "react";
import { terminalInput } from "../../terminal/focus.ts";
import { useShells } from "../../subjects/shells.ts";
import { useProjects } from "../project.tsx";
import { navigate, useRoute } from "../router.tsx";
import type { Route } from "../routes.ts";

/** How long a terminal may take to be drawn and still be given focus. */
const DRAWN_WITHIN_MS = 10_000;

/** As many of the newest shells as the rail asks for first, so the page holds them once. */
const SHELLS = 100;

/** The states of a shell with a terminal to type in, or about to have one. */
const RUNS: ReadonlySet<string> = new Set(["creating", "running"]);

const hasTerminal = (route: Route | undefined): route is Route =>
  route?.name === "agent" || route?.name === "shell";

/**
 * Puts focus in the page's terminal once it is drawn, and returns what gives that up. A key, a
 * press or a move to another page gives it up too: the person has gone on to something else.
 */
export function focusOnceDrawn(): () => void {
  const path = window.location.pathname;
  const giving = new AbortController();
  const stop = () => giving.abort();
  const look = () => {
    const input = terminalInput(document);
    if (input === null) return;
    stop();
    input.focus({ preventScroll: true });
  };
  const drawn = new MutationObserver(look);
  const late = setTimeout(stop, DRAWN_WITHIN_MS);
  giving.signal.addEventListener("abort", () => {
    drawn.disconnect();
    clearTimeout(late);
  });
  const moved = () => {
    if (window.location.pathname !== path) stop();
  };
  const { signal } = giving;
  window.addEventListener("keydown", stop, { capture: true, signal });
  window.addEventListener("pointerdown", stop, { capture: true, signal });
  window.addEventListener("popstate", moved, { signal });
  drawn.observe(document.body, { childList: true, subtree: true });
  look();
  return stop;
}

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
  const giveUp = useRef<(() => void) | null>(null);
  useEffect(() => {
    if (hasTerminal(route)) last.current = route;
  }, [route]);
  useEffect(() => () => giveUp.current?.(), []);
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
    navigate(to);
    giveUp.current?.();
    giveUp.current = focusOnceDrawn();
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
