import { Button } from "@bazhen/web-ui/Button.tsx";
import { Lamp } from "@bazhen/web-ui/Lamp.tsx";
import { Landmark } from "@bazhen/web-ui/Landmark.tsx";
import { Tabs } from "@bazhen/web-ui/Tabs.tsx";
import type { TuiTheme } from "@bazhen/protocol/web";
import { type KeyboardEvent, useEffect, useRef, useState } from "react";
import { ShellNotice } from "../shells/ShellNotice.tsx";
import { ShellPane, type ShellPaneProps, standingOf } from "../shells/ShellPane.tsx";
import { type DockedShell, closes, shownShell, tabClose, tabNames } from "./dock-shells.ts";
import "./dock.css";

export type DockPosition = "bottom" | "right";

/** An agent's shells, and what can be done to them, wherever they are drawn. */
export type AgentShellsProps = Pick<ShellPaneProps, "now" | "onOffer"> & {
  shells: readonly DockedShell[];
  /** How many more it has than are given. */
  unlisted: number;
  /** The shell to show, or the first where that is none of them. */
  picked: string | null;
  onPick: (id: string) => void;
  /** A click on a shell's tab, or Enter on it. */
  onOpen: (id: string) => void;
  /** When this page sent each shell's Force close, and the shells an action is pending on. */
  closedAt: ReadonlyMap<string, number>;
  pending: ReadonlySet<string>;
  /** Opens a shell beside the agent; absent while it can't have one. */
  onNew: (() => void) | undefined;
  opening: boolean;
};

export type ShellDockProps = AgentShellsProps & {
  /** The agent's theme, which the dock's own row is drawn in. */
  theme: TuiTheme;
  /**
   * Closes a shell, ending `confirmed` alone if a program is named. It gives null once closed, or
   * the program found running that wasn't confirmed; the caller says any other failure itself.
   */
  onClose: (shell: DockedShell, confirmed: string | null) => Promise<string | null>;
  /** A shell is being closed, by anything but a key on its tab, which leaves focus on the tabs. */
  onLeave: (id: string) => void;
  position: DockPosition;
  /** Moves it to its other place; absent where it fits in no other. */
  onMove: (() => void) | undefined;
  expanded: boolean;
  onExpand: () => void;
  onHide: () => void;
};

/** A shell's tab: its lamp and its name, with how it stands in words. */
export const ShellTab = ({
  shell,
  name,
  now,
  closedAt,
}: {
  shell: DockedShell;
  name: string;
  now: number;
  closedAt: number | undefined;
}) => {
  const { lamp, word } = standingOf(shell, now, closedAt);
  return (
    <>
      <Lamp state={lamp} />
      <span className="tab-label">{name}</span>
      <span className="visually-hidden">{`, ${word}`}</span>
    </>
  );
};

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

/**
 * Keeps focus in the dock's row when what held it there goes, as a closed tab does: it moves to the
 * selected tab, or to the row's first button once there is none. After `byKey`, a close by a key,
 * focus React Aria gives the closed tab's neighbour goes on to the selected tab too: the next
 * Delete would close a shell other than the one shown. The person's next key or press ends that.
 */
function useKeptFocus() {
  const row = useRef<HTMLDivElement>(null);
  const held = useRef<Element | null>(null);
  const closing = useRef(false);
  const land = () => {
    const to = row.current?.querySelector<HTMLElement>(
      "[role=tab][aria-selected=true], .dock-new-slot button",
    );
    to?.focus();
  };
  useEffect(() => {
    if (held.current?.isConnected !== false || document.activeElement !== document.body) return;
    held.current = null;
    land();
  });
  const onFocus = ({ target }: { target: Element }) => {
    held.current = target;
    if (closing.current && target.matches("[role=tab]:not([aria-selected=true])")) land();
  };
  const byKey = () => {
    closing.current = true;
  };
  const onActed = () => {
    closing.current = false;
  };
  const onBlur = (event: { relatedTarget: Element | null }) => {
    if (event.relatedTarget !== null) held.current = null;
  };
  const handlers = {
    onFocus,
    onBlur,
    onKeyDownCapture: onActed,
    onPointerDownCapture: onActed,
  };
  return { row, land, byKey, handlers };
}

/** An agent's shells as tabs, the picked one's terminal under them. */
export function ShellDock({
  shells,
  unlisted,
  picked,
  onPick,
  onOpen,
  now,
  closedAt,
  pending,
  onOffer,
  onNew,
  opening,
  theme,
  onClose,
  onLeave,
  position,
  onMove,
  expanded,
  onExpand,
  onHide,
}: ShellDockProps) {
  const [asked, setAsked] = useState<{ id: string; program: string } | null>(null);
  const [closing, setClosing] = useState<ReadonlySet<string>>(new Set());
  const { row, land, byKey, handlers } = useKeptFocus();
  const names = tabNames(shells);
  const shown = shownShell(shells, picked);
  const send = (shell: DockedShell, confirmed: string | null) => {
    if (closing.has(shell.id)) return;
    setClosing((all) => new Set(all).add(shell.id));
    onClose(shell, confirmed)
      .then(
        (found) => setAsked(found === null ? null : { id: shell.id, program: found }),
        () => setAsked(null),
      )
      .finally(() => setClosing((all) => new Set([...all].filter((id) => id !== shell.id))));
  };
  const close = (id: string, by: "press" | "key") => {
    const shell = shells.find((one) => one.id === id);
    if (shell === undefined) return;
    const how = tabClose(shell, standingOf(shell, now, closedAt.get(id)));
    const asks = how.by === "close" && how.program !== null;
    if (by === "key") byKey();
    if (by === "press" && how.by !== "nothing" && !asks) onLeave(id);
    if (how.by === "offer") onOffer(id, how.offer);
    else if (how.by === "close" && how.program === null) send(shell, null);
    else if (how.by === "close" && how.program !== null) {
      onPick(id);
      setAsked({ id, program: how.program });
    }
  };
  const label = shown === undefined ? "" : (names.get(shown.id) ?? shown.label);
  const asking = asked !== null && asked.id === shown?.id ? asked.program : null;
  return (
    <Landmark
      as="aside"
      role="complementary"
      label="Shells for this agent"
      className="dock"
      data-terminal={theme}
    >
      <div ref={row} className="dock-tabs" {...handlers}>
        <Tabs
          label="Shells"
          items={shells.map((shell) => {
            const name = names.get(shell.id) ?? shell.label;
            const at = closedAt.get(shell.id);
            return {
              id: shell.id,
              name,
              closes: tabClose(shell, standingOf(shell, now, at)).by !== "nothing",
              label: <ShellTab shell={shell} name={name} now={now} closedAt={at} />,
            };
          })}
          selected={shown?.id ?? ""}
          onSelect={(id) => {
            setAsked(null);
            onPick(id);
          }}
          onOpen={onOpen}
          onClose={close}
          actions={
            <>
              {onNew !== undefined && (
                <span className="dock-new-slot">
                  <Button size="sm" variant="quiet" isPending={opening} onPress={onNew}>
                    + Shell here
                  </Button>
                </span>
              )}
              {unlisted > 0 && (
                <span className="dock-unlisted">{`${unlisted} more not shown`}</span>
              )}
              <span className="dock-gap" />
              {onMove !== undefined && (
                <span className="dock-move">
                  <Button size="sm" onPress={onMove}>
                    {position === "right" ? "Move to bottom" : "Move right"}
                  </Button>
                </span>
              )}
              <Button size="sm" onPress={onExpand}>
                {expanded ? "Restore" : "Expand"}
              </Button>
              <Button size="sm" variant="quiet" onPress={onHide}>
                Hide
              </Button>
            </>
          }
        >
          {shown !== undefined && (
            <ShellPane
              shell={shown}
              now={now}
              closedAt={closedAt.get(shown.id)}
              pending={pending.has(shown.id)}
              onOffer={(id, offer) => {
                if (closes(offer)) onLeave(id);
                onOffer(id, offer);
              }}
            >
              {asking !== null && (
                <CloseAsk
                  key={asking}
                  program={asking}
                  label={label}
                  pending={closing.has(shown.id)}
                  onYes={() => {
                    send(shown, asking);
                    // Its button is disabled while the close is on its way, which drops focus.
                    land();
                    onLeave(shown.id);
                  }}
                  onNo={() => {
                    setAsked(null);
                    land();
                  }}
                />
              )}
            </ShellPane>
          )}
        </Tabs>
      </div>
      {shown === undefined && (
        <p className="dock-empty">
          {onNew === undefined
            ? "No shells for this agent."
            : "No shells for this agent. + Shell here opens one in its worktree."}
        </p>
      )}
    </Landmark>
  );
}
