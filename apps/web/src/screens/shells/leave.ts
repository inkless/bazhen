import { useEffect, useState } from "react";
import { useIsEmpty } from "../../shell/beginning.ts";
import { navigateInstead, useCameFrom } from "../../shell/router.tsx";
import { HOME, type Route, pathOf } from "../../shell/routes.ts";
import { visits } from "../../shell/visits.ts";
import { useFleet } from "../../subjects/fleet.ts";
import {
  SHELLS_SHOWN,
  type ShellListRow,
  useShells,
  useShellTries,
} from "../../subjects/shells.ts";

type OpenShellRow = Pick<ShellListRow, "id" | "state" | "linkedAgentId">;

/**
 * Where a person goes from the shell `closed`, once it is: to the first of `before` that is still
 * there, or else to the newest standalone shell at work. None gives null.
 */
export function placeAfter(
  closed: string,
  before: readonly Route[],
  shells: readonly OpenShellRow[],
  agents: readonly { readonly id: string }[],
): Route | null {
  const open = shells.filter(({ id, state }) => id !== closed && state !== "closing");
  const isThere = (route: Route) =>
    (route.name === "shell" && open.some(({ id }) => id === route.id)) ||
    (route.name === "agent" && agents.some(({ id }) => id === route.id));
  const back = before.find(isThere);
  if (back !== undefined) return back;
  const other = open.find((shell) => shell.linkedAgentId === null && shell.state === "running");
  return other === undefined ? null : { name: "shell", id: other.id };
}

/**
 * Takes the person off the page of shell `id` once it closes under them, however it was closed: a
 * `shell` null from the start was closed before they came, and one an action is replacing goes to
 * its new one. With nowhere to go and nothing left in Bazhen, it is to Needs you, which welcomes
 * them. It says whether they are on their way. The page and its Details both call it, as a
 * narrow window draws one of them alone, and the first to act takes them.
 */
export function useLeaveClosed(id: string, shell: object | null | undefined): boolean {
  const shells = useShells(SHELLS_SHOWN);
  const fleet = useFleet();
  const from = useCameFrom();
  const { tries } = useShellTries();
  const [seen, setSeen] = useState(false);
  if (shell && !seen) setSeen(true);
  /** Settled once, as the shell closes: one opened later draws nobody off this page. */
  const [to, setTo] = useState<Route | null | undefined>();
  const isEmpty = useIsEmpty(id);
  const isRead = shells.status !== "loading" && fleet.status !== "loading" && isEmpty !== undefined;
  if (seen && shell === null && to === undefined && isRead && tries.get(id)?.flying !== true) {
    const before = from === undefined ? visits() : [...visits(), from];
    const place = placeAfter(id, before, shells.data?.shells ?? [], fleet.data?.agents ?? []);
    setTo(place ?? (isEmpty ? HOME : null));
  }
  useEffect(() => {
    const isHere = window.location.pathname === pathOf({ name: "shell", id });
    if (to && isHere) navigateInstead(to);
  }, [id, to]);
  return Boolean(to);
}
