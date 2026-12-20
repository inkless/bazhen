import { useState, type ReactNode } from "react";
import type { Agent, Shell } from "@bazhen/protocol/web";
import { closeShell, openShell } from "../api.ts";
import { useAppKey } from "../app-keys/AppKeys.tsx";
import { stepThrough } from "../app-keys/step.ts";
import { deviceStorage } from "../storage.ts";
import { newTerminalTheme } from "../terminal/settings.ts";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { Tabs } from "@bazhen/web-ui/Tabs.tsx";
import { useAction } from "./action.ts";
import { dockLayout, useDockLayout } from "./layout.ts";
import { isBusy, linkedShells, shellLabel } from "./model.ts";
import { STATE_TONE, agentLabel } from "../fleet/model.ts";
import { Lamp } from "@bazhen/web-ui/Lamp.tsx";
import { StatusChip } from "@bazhen/web-ui/StatusChip.tsx";
import { ShellPane } from "./ShellPane.tsx";

/** The tab that holds the agent's own TUI where the screen is too narrow for both. */
const AGENT_TAB = "agent";

/**
 * An agent's linked shells, as tabs under its TUI: one shell's terminal at a time, so the dock
 * streams one terminal however many shells it holds. Given `agentView`, where there is no room
 * for the TUI and a shell together, the agent's TUI is its first tab instead of sitting above it,
 * so each gets the full height, or is all the dock shows while there is no shell.
 * Otherwise where it sits, below the TUI or to its right, and whether it shows are this
 * device's own choice.
 */
export function Dock({
  agent,
  shells,
  agentView,
  failed,
}: {
  agent: Agent;
  shells: readonly Shell[];
  agentView?: ReactNode;
  failed: (e: unknown) => void;
}) {
  const { pending, act } = useAction(failed);
  const layout = dockLayout();
  const { position, hidden, canSit } = useDockLayout();
  const mine = linkedShells(shells, agent.id);
  const [picked, setPicked] = useState<string | null>(null);
  const selected = mine.find((s) => s.id === picked);
  const shown = selected ?? (agentView === undefined ? mine[0] : undefined);
  const lost = mine.filter((s) => s.state === "lost" && s.commands.includes("close"));
  const tabs = [
    ...(agentView === undefined ? [] : [{ id: AGENT_TAB, label: agentLabel(agent) }]),
    ...mine.map((shell) => ({ id: shell.id, label: <ShellTab shell={shell} /> })),
  ];
  // With no shell to switch to, the agent's TUI needs no tab of its own.
  const alone = agentView !== undefined && mine.length === 0;
  // Hiding is for a dock beside the TUI; where the TUI is a tab here, there is nothing to hide.
  const showing = agentView !== undefined || !hidden;
  const newShell = () =>
    act(
      () => openShell({ linkedAgentId: agent.id }, newTerminalTheme(deviceStorage)),
      (r) => setPicked(r.terminalId),
    );
  const toggle = () => layout.write({ position: layout.read().position, hidden: !hidden });
  const tabIds = showing && !alone ? tabs.map((t) => t.id) : [];
  const step = (by: 1 | -1) => () => {
    const to = stepThrough(tabIds, shown?.id ?? AGENT_TAB, by);
    if (to !== undefined) setPicked(to);
  };
  useAppKey("shell.previous", tabIds.length > 1 ? step(-1) : undefined);
  useAppKey("shell.next", tabIds.length > 1 ? step(1) : undefined);
  useAppKey("shell.new", agent.canOpenShell && !pending ? newShell : undefined);
  useAppKey("dock.toggle", agentView === undefined ? toggle : undefined);

  return (
    <section
      className={`dock dock-${position}${showing && tabs.length > 0 ? " dock-open" : ""}`}
      aria-label="shells"
    >
      <header className="dock-head">
        <h3>Shells</h3>
        {agent.canOpenShell && (
          <Button isDisabled={pending} onPress={newShell}>
            + Shell here
          </Button>
        )}
        {lost.length > 1 && (
          <Button variant="quiet" isDisabled={pending} onPress={() => act(() => dismissAll(lost))}>
            Dismiss all lost
          </Button>
        )}
        {agentView === undefined && (
          <>
            <span className="spacer" />
            {canSit && (
              <Button
                variant="quiet"
                aria-pressed={position === "right"}
                onPress={() =>
                  layout.write({ position: position === "right" ? "bottom" : "right", hidden })
                }
              >
                Dock right
              </Button>
            )}
            <Button variant="quiet" aria-expanded={!hidden} onPress={toggle}>
              {hidden ? `Show shells (${mine.length})` : "Hide shells"}
            </Button>
          </>
        )}
      </header>
      {showing && alone && agentView}
      {showing && !alone && tabs.length > 0 && (
        <Tabs
          label={`${agentLabel(agent)} shells`}
          items={tabs}
          selected={shown?.id ?? AGENT_TAB}
          onSelect={setPicked}
        >
          {shown === undefined ? (
            agentView
          ) : (
            <ShellPane key={shown.id} shell={shown} onRestarted={setPicked} failed={failed} />
          )}
        </Tabs>
      )}
    </section>
  );
}

/** A shell's tab: a dot while something runs in it, its name, and whether it is lost or failed. */
function ShellTab({ shell }: { shell: Shell }) {
  return (
    <>
      <Lamp state={isBusy(shell) ? "working" : "idle"} />
      {isBusy(shell) && <span className="visually-hidden">running </span>}
      {shellLabel(shell)}
      {(shell.state === "lost" || shell.state === "failed") && (
        <StatusChip tone={STATE_TONE[shell.state]} label={shell.state} />
      )}
    </>
  );
}

/** Dismisses each lost shell, one after another, so a refusal stops the rest. */
async function dismissAll(lost: readonly Shell[]): Promise<void> {
  for (const shell of lost) await closeShell(shell.id, shell.generation);
}
