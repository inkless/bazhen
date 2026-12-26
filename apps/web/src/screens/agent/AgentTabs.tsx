import type { TuiTheme } from "@bazhen/protocol/web";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { Lamp } from "@bazhen/web-ui/Lamp.tsx";
import { Tabs } from "@bazhen/web-ui/Tabs.tsx";
import { type ReactNode, useRef } from "react";
import { DetailsButton } from "../../shell/DetailsButton.tsx";
import { AgentLabel } from "../../subjects/agent-name.tsx";
import { lampOf } from "../fleet/line.ts";
import { inTabs, useShellClosing } from "../shells/closing.tsx";
import { closes } from "../shells/shell-close.ts";
import { ShellPane } from "../shells/ShellPane.tsx";
import type { AgentSummary } from "./agent.ts";
import { type DockedShell, tabNames } from "./dock-shells.ts";
import { type AgentShellsProps, ShellTab } from "./ShellDock.tsx";
import "./dock.css";

const AGENT = "agent";
const CHANGES = "changes";

export type AgentTabChanges = {
  label: string;
  isPicked: boolean;
  onPick: () => void;
  panel: ReactNode;
};

export type AgentTabsProps = Omit<AgentShellsProps, "onPick" | "onOpen"> & {
  agent: AgentSummary;
  /** The agent's theme, which the tabs are drawn in. */
  theme: TuiTheme;
  /** Picks a shell, or the agent with null. */
  onPick: (id: string | null) => void;
  /** A click on the tab of a shell, or of the agent with null, or Enter on it. */
  onOpen: (id: string | null) => void;
  /** Closes a shell, as the dock's does. */
  onClose: (shell: DockedShell, confirmed: string | null) => Promise<string | null>;
  /** A shell is being closed, so focus is to go to what is shown next. */
  onLeave: (id: string) => void;
  /** The agent's own terminal, drawn while no shell of it is picked. */
  terminal: ReactNode;
  /** What the agent changed, as a tab after its own; left out where that shows beside the tabs. */
  changes?: AgentTabChanges | undefined;
  /** The tabs are the window's only line, a compact one's: they say all, and open Details. */
  isOnlyLine: boolean;
};

/**
 * In a compact window, or a room for one terminal: the agent, what it changed and its shells as
 * tabs, the picked one filling the screen.
 */
export function AgentTabs({
  agent,
  theme,
  shells,
  unlisted,
  picked,
  onPick,
  onOpen,
  now,
  closedAt,
  pending,
  onOffer,
  onClose,
  onLeave,
  onNew,
  opening,
  terminal,
  changes,
  isOnlyLine,
}: AgentTabsProps) {
  // A phone has room for one name, and what runs says more than where.
  const names = tabNames(
    shells.map(({ id, label, foreground }) => ({ id, label: foreground?.command ?? label })),
  );
  const isChanges = changes?.isPicked === true;
  const shown = isChanges ? undefined : shells.find(({ id }) => id === picked);
  const tabs = useRef<HTMLDivElement>(null);
  const { ask, forget } = useShellClosing({
    shells,
    shown,
    label: shown === undefined ? "" : (names.get(shown.id) ?? shown.label),
    now,
    closedAt,
    onOffer,
    onClose,
    onLeave,
    onPick,
    land: () => tabs.current?.querySelector<HTMLElement>("[role=tab][aria-selected=true]")?.focus(),
    focused: () => inTabs(tabs.current),
  });
  const isAlone = isOnlyLine && shells.length === 0 && unlisted === 0;
  const { lamp, word } = lampOf({ ...agent, startPhase: agent.starting?.phase ?? null });
  const own = (
    <>
      <Lamp state={lamp} />
      <span className="tab-label">
        <AgentLabel label={agent.label} />
      </span>
      {isAlone ? (
        <>
          <span className="visually-hidden">, </span>
          <span className="agent-tabs-word">{word}</span>
        </>
      ) : (
        <span className="visually-hidden">{`, ${word}`}</span>
      )}
    </>
  );
  return (
    <div ref={tabs} className="agent-tabs" data-terminal={theme}>
      <Tabs
        label="The agent and its shells"
        items={[
          { id: AGENT, label: own },
          ...(changes === undefined ? [] : [{ id: CHANGES, label: changes.label }]),
          ...shells.map((shell) => ({
            id: shell.id,
            label: (
              <ShellTab
                shell={shell}
                name={names.get(shell.id) ?? shell.label}
                now={now}
                closedAt={closedAt.get(shell.id)}
              />
            ),
          })),
        ]}
        selected={isChanges ? CHANGES : (shown?.id ?? AGENT)}
        onSelect={(id) => {
          forget();
          if (id === CHANGES) changes?.onPick();
          else onPick(id === AGENT ? null : id);
        }}
        onOpen={(id) => {
          if (id !== CHANGES) onOpen(id === AGENT ? null : id);
        }}
        actions={
          <>
            {unlisted > 0 && <span className="dock-unlisted">{`${unlisted} more not shown`}</span>}
            {onNew !== undefined && (
              <Button
                size="sm"
                variant="quiet"
                {...(isAlone ? {} : { "aria-label": "New shell here" })}
                isPending={opening}
                onPress={onNew}
              >
                {isAlone ? "+ Shell" : "+"}
              </Button>
            )}
            {isOnlyLine && <DetailsButton />}
          </>
        }
      >
        {isChanges ? (
          changes.panel
        ) : shown === undefined ? (
          terminal
        ) : (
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
  );
}
