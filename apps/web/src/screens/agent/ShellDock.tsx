import { Button } from "@bazhen/web-ui/Button.tsx";
import { Lamp } from "@bazhen/web-ui/Lamp.tsx";
import { Landmark } from "@bazhen/web-ui/Landmark.tsx";
import { Tabs } from "@bazhen/web-ui/Tabs.tsx";
import type { TuiTheme } from "@bazhen/protocol/web";
import { type ReactNode, useEffect, useRef } from "react";
import { PanelCorner } from "../../shell/PanelCorner.tsx";
import type { Place } from "../../subjects/panels.ts";
import { inTabs, useShellClosing } from "../shells/closing.tsx";
import { closes, shellClose } from "../shells/shell-close.ts";
import { ShellPane, type ShellPaneProps, standingOf } from "../shells/ShellPane.tsx";
import { type DockedShell, shownShell, tabNames } from "./dock-shells.ts";
import "./dock.css";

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
  /** A shell is being closed, so focus is to go to what is shown next. */
  onLeave: (id: string) => void;
  place: Place;
  /** Moves it to its other place; absent where it fits in no other. */
  onMove: (() => void) | undefined;
  /** Whether it has the whole room, and whether there is any for it beside the terminal. */
  isFull: boolean;
  hasRoom: boolean;
  /** Gives it the whole room, or its own size back; absent where it has one size. */
  onResize: (() => void) | undefined;
  /** The edge that resizes it. */
  edge?: ReactNode;
  /** Puts the dock away; its shells go on. */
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

/**
 * Keeps focus in the dock's row when what held it there goes, as a closed tab does: it moves to the
 * selected tab, or to the row's first button once there is none.
 */
function useKeptFocus() {
  const row = useRef<HTMLDivElement>(null);
  const held = useRef<Element | null>(null);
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
  const onFocus = (event: { target: Element }) => {
    held.current = event.target;
  };
  const onBlur = (event: { relatedTarget: Element | null }) => {
    if (event.relatedTarget !== null) held.current = null;
  };
  return { row, land, onFocus, onBlur };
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
  place,
  onMove,
  isFull,
  hasRoom,
  onResize,
  edge,
  onHide,
}: ShellDockProps) {
  const { row, land, onFocus, onBlur } = useKeptFocus();
  const names = tabNames(shells);
  const shown = shownShell(shells, picked);
  const label = shown === undefined ? "" : (names.get(shown.id) ?? shown.label);
  const { close, ask, forget } = useShellClosing({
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
    focused: () => inTabs(row.current),
  });
  return (
    <Landmark
      as="aside"
      role="complementary"
      label="Shells for this agent"
      className="dock"
      data-terminal={theme}
      data-place={place}
      data-full={isFull || undefined}
      data-over={!hasRoom || undefined}
    >
      {edge}
      <div ref={row} className="dock-tabs" onFocus={onFocus} onBlur={onBlur}>
        <Tabs
          label="Shells"
          items={shells.map((shell) => {
            const name = names.get(shell.id) ?? shell.label;
            const at = closedAt.get(shell.id);
            return {
              id: shell.id,
              name,
              closes: shellClose(shell, standingOf(shell, now, at)).by !== "nothing",
              label: <ShellTab shell={shell} name={name} now={now} closedAt={at} />,
            };
          })}
          selected={shown?.id ?? ""}
          onSelect={(id) => {
            forget();
            onPick(id);
          }}
          onOpen={onOpen}
          onClose={close}
          actions={
            <>
              {onNew !== undefined && (
                <span className="dock-new-slot">
                  <Button size="sm" variant="quiet" isPending={opening} onPress={onNew}>
                    +<span className="dock-new-words"> Shell here</span>
                  </Button>
                </span>
              )}
              {unlisted > 0 && (
                <span className="dock-unlisted">{`${unlisted} more not shown`}</span>
              )}
              <span className="dock-gap" />
              <PanelCorner
                panel="Shells"
                action="dock.toggle"
                move={onMove && { to: place === "right" ? "bottom" : "right", onMove }}
                size={onResize && { isFull, onToggle: onResize }}
                onHide={onHide}
              />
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
              {ask}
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
