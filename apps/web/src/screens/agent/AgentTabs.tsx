import type { TuiTheme } from "@bazhen/protocol/web";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { Lamp } from "@bazhen/web-ui/Lamp.tsx";
import { Tabs } from "@bazhen/web-ui/Tabs.tsx";
import { type ReactNode, use } from "react";
import { DetailsButton, DetailsContext } from "../../shell/DetailsButton.tsx";
import { AgentLabel, atName } from "../../subjects/agent-name.tsx";
import { lampOf } from "../fleet/line.ts";
import { ShellPane } from "../shells/ShellPane.tsx";
import type { AgentSummary } from "./agent.ts";
import { tabNames } from "./dock-shells.ts";
import { type AgentShellsProps, ShellTab } from "./ShellDock.tsx";
import "./dock.css";

const AGENT = "agent";

export type AgentTabsProps = Omit<AgentShellsProps, "onPick" | "onOpen"> & {
  agent: AgentSummary;
  /** The agent's theme, which the tabs are drawn in. */
  theme: TuiTheme;
  /** Picks a shell, or the agent with null. */
  onPick: (id: string | null) => void;
  /** A click on the tab of a shell, or of the agent with null, or Enter on it. */
  onOpen: (id: string | null) => void;
  /** The agent's own terminal, drawn while no shell of it is picked. */
  terminal: ReactNode;
};

/** On a phone: the agent and its shells as tabs, the picked one filling the screen. */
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
  onNew,
  opening,
  terminal,
}: AgentTabsProps) {
  // A phone has room for one name, and what runs says more than where.
  const names = tabNames(
    shells.map(({ id, label, foreground }) => ({ id, label: foreground?.command ?? label })),
  );
  const shown = shells.find(({ id }) => id === picked);
  // Its line is a compact window's only one: it says all, and opens Details.
  const isOnlyLine = use(DetailsContext) !== null;
  const isAlone = isOnlyLine && shells.length === 0 && unlisted === 0;
  const { lamp, word } = lampOf({ ...agent, startPhase: agent.starting?.phase ?? null });
  const own = (
    <>
      <Lamp state={lamp} />
      <span className="tab-label">
        <AgentLabel label={atName(agent.name)} />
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
    <div className="agent-tabs" data-terminal={theme}>
      <Tabs
        label="The agent and its shells"
        items={[
          { id: AGENT, label: own },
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
        selected={shown?.id ?? AGENT}
        onSelect={(id) => onPick(id === AGENT ? null : id)}
        onOpen={(id) => onOpen(id === AGENT ? null : id)}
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
            <DetailsButton />
          </>
        }
      >
        {shown === undefined ? (
          terminal
        ) : (
          <ShellPane
            shell={shown}
            now={now}
            closedAt={closedAt.get(shown.id)}
            pending={pending.has(shown.id)}
            onOffer={onOffer}
          />
        )}
      </Tabs>
    </div>
  );
}
