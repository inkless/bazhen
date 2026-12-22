import { useCallback, useEffect, useRef, useState } from "react";
import { navigateFromHere } from "../../shell/router.tsx";
import { useToast } from "../../shell/toasts.tsx";
import { refusalOf } from "../../subjects/refusal.ts";
import {
  type SeenShell,
  type ShellActions,
  useCloseTimes,
  useShellActions,
  useShellTries,
} from "../../subjects/shells.ts";
import { failureOf } from "../needs-you/NeedRowView.tsx";
import type { ShellLineRow } from "./folders.ts";
import { CLOSES_WITHIN_MS, OFFER_LABELS, type ShellOffer, shellStanding } from "./standing.ts";

/** A shell, listed or open, as its offers act on it. */
export type OfferedShell = Pick<ShellLineRow, "id" | "state" | "label"> & SeenShell;

/** Says Try again found the shell no longer as the person saw it, so nothing was opened. */
const CHANGED = Symbol("changed");

/** The folder to try `shell` again in, if it is still the failed shell the person saw. */
async function folderToRetry(actions: ShellActions, shell: OfferedShell): Promise<string> {
  const read = await actions.read(shell.id);
  const facts = { ...read, needsRestart: read.needsRestart !== null };
  const { offers } = shellStanding(facts, Date.now());
  if (read.generation !== shell.generation || !offers.includes("try-again")) throw CHANGED;
  return read.cwd;
}

/** Asks the daemon for `offer` on `shell`. */
async function ask(actions: ShellActions, shell: OfferedShell, offer: ShellOffer, key: string) {
  const go = navigateFromHere();
  const goTo = (id: string) => go({ name: "shell", id });
  switch (offer) {
    case "force-close":
      return actions.close(shell, key);
    case "dismiss":
      // The daemon takes force only of a shell that is closing, which nothing else may ever end.
      return actions.close(shell, key, { force: shell.state === "closing" });
    case "restart":
    case "restart-and-type":
      return goTo(await actions.restart(shell, key, offer === "restart-and-type"));
    case "try-again":
      // Never a row's folder: a list may cut it, which would name another folder.
      return goTo(await actions.open(key, await folderToRetry(actions, shell)));
  }
}

/** Whether a close was taken, but nothing yet proves the shell ended: its row goes on to say so. */
const unconfirmed = (error: unknown) => refusalOf(error).code === "server_unconfirmed";

/**
 * Acts on the shells of a list, or on the open one, each once at a time wherever it is drawn. It
 * gives the shells with an action pending, when this page sent each close, and what to call on a
 * press. A refusal is said in a toast that stays until it is tried again, under the same key, or
 * its shell goes while this is drawn: one refused after the person has left its page is still
 * theirs to read.
 */
export function useOffers(shells: readonly OfferedShell[]) {
  const actions = useShellActions();
  const { show, close } = useToast();
  const { tries, take, land, drop } = useShellTries();
  const [said, setSaid] = useState<ReadonlyMap<string, string>>(new Map());
  const { closedAt, keep, forget } = useCloseTimes();
  const latest = useRef({ shells, said });
  useEffect(() => {
    latest.current = { shells, said };
    for (const [id, toast] of said) {
      if (!shells.some((shell) => shell.id === id)) close(toast);
    }
  }, [shells, said, close]);

  const begin = useCallback(
    function start(shell: OfferedShell, offer: ShellOffer, key: string) {
      const { id, label } = shell;
      if (!take(id, shell)) return;
      const before = latest.current.said.get(id);
      if (before !== undefined) close(before);
      // Kept from the send, as the shell reads as closing before its close is answered.
      if (offer === "force-close") keep(id, Date.now(), CLOSES_WITHIN_MS);
      ask(actions, shell, offer, key).then(
        () => {
          land(id);
          // The failed one goes only once there is another, so a refusal loses nothing.
          if (offer === "try-again") start(shell, "dismiss", actions.newKey());
          if (offer === "force-close") show(`${label} was closed. Its start slot is free.`);
        },
        (error: unknown) => {
          if (error === CHANGED) {
            land(id);
            show(`${label} was already restarted or changed, so no new shell was opened.`, {
              failure: true,
            });
            return;
          }
          if (offer === "force-close" && unconfirmed(error)) {
            land(id);
            return;
          }
          if (offer === "force-close") {
            forget(id);
          }
          const toast = show(`${OFFER_LABELS[offer]} didn't go through for ${label}.`, {
            failure: true,
            detail: failureOf(error),
            action: {
              label: "Try again",
              onAction: () => {
                close(toast);
                start(shell, offer, key);
              },
            },
          });
          drop(id);
          setSaid((all) => new Map(all).set(id, toast));
        },
      );
    },
    [actions, show, close, keep, forget, take, land, drop],
  );

  const pending = new Set(
    shells.flatMap(({ id, state, generation }) => {
      const taken = tries.get(id);
      if (taken === undefined) return [];
      const unchanged = taken.seen.state === state && taken.seen.generation === generation;
      return taken.flying || unchanged ? [id] : [];
    }),
  );
  const onOffer = useCallback(
    (id: string, offer: ShellOffer) => {
      const shell = latest.current.shells.find((row) => row.id === id);
      if (shell === undefined) return;
      begin(shell, offer, actions.newKey());
    },
    [actions, begin],
  );
  return { pending, closedAt, onOffer };
}
