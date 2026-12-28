import type { TuiTheme } from "@bazhen/protocol/web";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { Lamp } from "@bazhen/web-ui/Lamp.tsx";
import { Tabs } from "@bazhen/web-ui/Tabs.tsx";
import { type ReactNode, use, useRef } from "react";
import { DetailsTabContext } from "../../shell/DetailsButton.tsx";
import { AgentLabel } from "../../subjects/agent-name.tsx";
import { RemoteTag } from "../../subjects/RemoteTag.tsx";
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
const DETAILS = "details";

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
  /** What the agent changed, as a tab after its own. */
  changes?: AgentTabChanges | undefined;
};

/**
 * In a compact window: the agent, what it changed, its shells and its Details as tabs, the picked one
 * filling the screen. They are its only line, so they say all.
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
}: AgentTabsProps) {
  // A phone has room for one name, and what runs says more than where.
  const names = tabNames(
    shells.map(({ id, label, foreground }) => ({ id, label: foreground?.command ?? label })),
  );
  const isChanges = changes?.isPicked === true;
  const details = use(DetailsTabContext);
  const isDetails = details?.isPicked === true;
  const shown = isChanges || isDetails ? undefined : shells.find(({ id }) => id === picked);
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
  const isAlone = shells.length === 0 && unlisted === 0;
  const { lamp, word } = lampOf({ ...agent, startPhase: agent.starting?.phase ?? null });
  const own = (
    <>
      <Lamp state={lamp} />
      <span className="tab-label">
        <AgentLabel label={agent.label} />
      </span>
      {agent.remote && <RemoteTag />}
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
          ...(details === null ? [] : [{ id: DETAILS, label: "Details", isApart: true }]),
        ]}
        selected={isDetails ? DETAILS : isChanges ? CHANGES : (shown?.id ?? AGENT)}
        onSelect={(id) => {
          forget();
          if (id === CHANGES) changes?.onPick();
          else if (id === DETAILS) details?.onPick();
          else onPick(id === AGENT ? null : id);
        }}
        onOpen={(id) => {
          if (id !== CHANGES && id !== DETAILS) onOpen(id === AGENT ? null : id);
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
          </>
        }
      >
        {isDetails ? (
          details.panel
        ) : isChanges ? (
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
