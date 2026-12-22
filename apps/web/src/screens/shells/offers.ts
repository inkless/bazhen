import { useCallback, useEffect, useRef, useState } from "react";
import { navigate } from "../../shell/router.tsx";
import { useToast } from "../../shell/toasts.tsx";
import { type SeenShell, type ShellActions, useShellActions } from "../../subjects/shells.ts";
import { failureOf } from "../needs-you/NeedRowView.tsx";
import type { ShellLineRow } from "./folders.ts";
import { type ListOffer, OFFER_LABELS } from "./standing.ts";

/** A row of the list, which its offers act on. */
export type OfferedShell = ShellLineRow & SeenShell;

const goTo = (id: string) => navigate({ name: "shell", id });

/** Asks the daemon for `offer` on `shell`. */
async function ask(actions: ShellActions, shell: OfferedShell, offer: ListOffer, key: string) {
  switch (offer) {
    case "force-close":
      return actions.close(shell, key);
    case "dismiss":
      // The daemon takes force only of a shell that is closing, which nothing else may ever end.
      return actions.close(shell, key, shell.state === "closing");
    case "restart":
    case "restart-and-type":
      return goTo(await actions.restart(shell, key, offer === "restart-and-type"));
  }
}

/** Whether a close was taken, but nothing yet proves the shell ended: its row goes on to say so. */
const unconfirmed = (error: unknown) =>
  typeof error === "object" &&
  error !== null &&
  "problem" in error &&
  typeof error.problem === "object" &&
  error.problem !== null &&
  "code" in error.problem &&
  error.problem.code === "server_unconfirmed";

/** One try on a shell: in flight until `settled`, and then pending until the shell's row changes. */
type Try = { shell: OfferedShell; state: "flying" | "landed" | "refused"; toast?: string };

/**
 * Acts on the shells of the list, each once at a time. It gives the shells with an action pending,
 * when this page sent each close, and what to call on a press. A refusal is said in a toast that
 * stays until it is tried again, under the same key, or its shell goes.
 */
export function useOffers(shells: readonly OfferedShell[]) {
  const actions = useShellActions();
  const { show, close } = useToast();
  const [tries, setTries] = useState<ReadonlyMap<string, Try>>(new Map());
  const [closedAt, setClosedAt] = useState<ReadonlyMap<string, number>>(new Map());
  const latest = useRef({ shells, tries });
  useEffect(() => {
    latest.current = { shells, tries };
    for (const [id, { toast }] of tries) {
      if (toast !== undefined && !shells.some((shell) => shell.id === id)) close(toast);
    }
  }, [shells, tries, close]);

  const flying = useRef(new Set<string>());
  const begin = useCallback(
    function start(shell: OfferedShell, offer: ListOffer, key: string) {
      const { id, label } = shell;
      if (flying.current.has(id)) return;
      flying.current.add(id);
      const settle = (next: Try) => {
        if (next.state !== "flying") flying.current.delete(id);
        setTries((all) => new Map(all).set(id, next));
      };
      const before = latest.current.tries.get(id)?.toast;
      if (before !== undefined) close(before);
      settle({ shell, state: "flying" });
      // Kept from the send, as the shell reads as closing before its close is answered.
      if (offer === "force-close") setClosedAt((all) => new Map(all).set(id, Date.now()));
      ask(actions, shell, offer, key).then(
        () => {
          settle({ shell, state: "landed" });
          if (offer === "force-close") show(`${label} was closed. Its start slot is free.`);
        },
        (error: unknown) => {
          if (offer === "force-close" && unconfirmed(error)) {
            settle({ shell, state: "landed" });
            return;
          }
          if (offer === "force-close") {
            setClosedAt((all) => new Map([...all].filter(([closed]) => closed !== id)));
          }
          const toast = show(`${OFFER_LABELS[offer]} didn't go through for ${label}.`, {
            failure: true,
            detail: failureOf(error),
            action: { label: "Try again", onAction: () => start(shell, offer, key) },
          });
          settle({ shell, state: "refused", toast });
        },
      );
    },
    [actions, show, close],
  );

  const pending = new Set(
    [...tries].flatMap(([id, { shell, state }]) =>
      state === "flying" || (state === "landed" && shells.includes(shell)) ? [id] : [],
    ),
  );
  const onOffer = useCallback(
    (id: string, offer: ListOffer) => {
      const shell = latest.current.shells.find((row) => row.id === id);
      if (shell === undefined) return;
      begin(shell, offer, actions.newKey());
    },
    [actions, begin],
  );
  return { pending, closedAt, onOffer };
}
