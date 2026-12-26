import { type KeyboardEvent, type ReactNode, useEffect, useRef, useState } from "react";
import { useAppKey } from "../../shell/keys/AppKeys.tsx";
import { type ClosableShell, shellClose } from "./shell-close.ts";
import { ShellNotice } from "./ShellNotice.tsx";
import { standingOf } from "./ShellPane.tsx";
import type { ShellOffer } from "./standing.ts";

/** Asks whether to end `program`. Its last button, which ends nothing, takes focus. */
function CloseAsk({
  program,
  label,
  pending,
  onYes,
  onNo,
}: {
  program: string;
  label: string;
  pending: boolean;
  onYes: () => void;
  onNo: () => void;
}) {
  const strip = useRef<HTMLDivElement>(null);
  useEffect(() => {
    [...(strip.current?.querySelectorAll("button") ?? [])].at(-1)?.focus();
  }, []);
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key !== "Escape" || pending) return;
    event.stopPropagation();
    onNo();
  };
  const text = `${program} is still running in ${label}. Closing the shell stops it.`;
  return (
    <div role="alertdialog" aria-label={text} onKeyDown={onKeyDown}>
      <ShellNotice
        ref={strip}
        words={{ tone: "caution", title: "", text }}
        acts={[
          { label: "Close it", onPress: onYes },
          { label: "Keep", onPress: onNo },
        ]}
        pending={pending}
      />
    </div>
  );
}

/** Whether focus is in what `tabs` shows, or on one of its tabs, and not on a button beside them. */
export const inTabs = (tabs: HTMLElement | null): boolean => {
  const active = document.activeElement;
  return (
    active !== null &&
    tabs?.contains(active) === true &&
    active.closest("[role=tab], [role=tabpanel]") !== null
  );
};

export type ShellClosing<Shell extends ClosableShell> = {
  shells: readonly Shell[];
  /** The one drawn, which the question is asked over and the key closes. */
  shown: Shell | undefined;
  /** What the question calls it. */
  label: string;
  now: number;
  closedAt: ReadonlyMap<string, number>;
  onOffer: (id: string, offer: ShellOffer) => void;
  /**
   * Closes a shell, ending `confirmed` alone if a program is named. It gives null once closed, or
   * the program found running that wasn't confirmed; the caller says any other failure itself.
   */
  onClose: (shell: Shell, confirmed: string | null) => Promise<string | null>;
  /** A shell is being closed, so focus is to go to what is shown next. */
  onLeave: (id: string) => void;
  /** Draws a shell, to ask over it. */
  onPick: (id: string) => void;
  /** Takes focus from the question as it goes. */
  land: () => void;
  /** Whether focus is in the shell drawn, so the key is for it. */
  focused: () => boolean;
};

/**
 * Closes shells, asking first over one that runs a program, and binds the key that closes the one
 * focus is in. The key does nothing with focus elsewhere, as in the agent's own terminal.
 */
export function useShellClosing<Shell extends ClosableShell>({
  shells,
  shown,
  label,
  now,
  closedAt,
  onOffer,
  onClose,
  onLeave,
  onPick,
  land,
  focused,
}: ShellClosing<Shell>): {
  close: (id: string) => void;
  ask: ReactNode;
  forget: () => void;
} {
  const [asked, setAsked] = useState<{ id: string; program: string } | null>(null);
  const [closing, setClosing] = useState<ReadonlySet<string>>(new Set());
  const send = (shell: Shell, confirmed: string | null) => {
    if (closing.has(shell.id)) return;
    setClosing((all) => new Set(all).add(shell.id));
    onClose(shell, confirmed)
      .then(
        (found) => setAsked(found === null ? null : { id: shell.id, program: found }),
        () => setAsked(null),
      )
      .finally(() => setClosing((all) => new Set([...all].filter((id) => id !== shell.id))));
  };
  const close = (id: string) => {
    const shell = shells.find((one) => one.id === id);
    if (shell === undefined) return;
    const how = shellClose(shell, standingOf(shell, now, closedAt.get(id)));
    const asks = how.by === "close" && how.program !== null;
    if (how.by !== "nothing" && !asks) onLeave(id);
    if (how.by === "offer") onOffer(id, how.offer);
    else if (how.by === "close" && how.program === null) send(shell, null);
    else if (how.by === "close" && how.program !== null) {
      onPick(id);
      setAsked({ id, program: how.program });
    }
  };
  useAppKey(
    "shell.close",
    shown &&
      (() => {
        if (focused()) close(shown.id);
      }),
  );
  const program = asked !== null && asked.id === shown?.id ? asked.program : null;
  return {
    close,
    forget: () => setAsked(null),
    ask: shown !== undefined && program !== null && (
      <CloseAsk
        key={program}
        program={program}
        label={label}
        pending={closing.has(shown.id)}
        onYes={() => {
          send(shown, program);
          // Its button is disabled while the close is on its way, which drops focus.
          land();
          onLeave(shown.id);
        }}
        onNo={() => {
          setAsked(null);
          land();
        }}
      />
    ),
  };
}
