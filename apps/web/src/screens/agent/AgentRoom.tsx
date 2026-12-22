import { useCallback, useEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { useAppKey } from "../../shell/keys/AppKeys.tsx";
import { navigate } from "../../shell/router.tsx";
import type { SizeClass } from "../../shell/Shell.tsx";
import { useDock } from "../../subjects/dock.ts";
import { refusalOf } from "../../subjects/refusal.ts";
import { type HowOpened, useShellActions } from "../../subjects/shells.ts";
import { inTerminal, terminalInput } from "../../terminal/focus.ts";
import { useWantsKeyBar } from "../../terminal/KeyBar.tsx";
import { useLastRoom } from "../../terminal/last-room.ts";
import { useClock } from "../live.ts";
import { useShellAttempts, useShellClose } from "../shells/close.ts";
import { useOffers } from "../shells/offers.ts";
import { AgentTabs } from "./AgentTabs.tsx";
import { AgentWell } from "./AgentWell.tsx";
import { type ReadAgent, openTerminal, summaryOf } from "./agent.ts";
import { DockedRoom } from "./DockedRoom.tsx";
import { type Typing, useRoomLayout } from "./dock-fit.ts";
import { shownShell } from "./dock-shells.ts";
import { ShellDock } from "./ShellDock.tsx";
import { ShellsButton } from "./ShellsButton.tsx";

/** How often a wait moves on while a shell opens or closes, and how often the clock does else. */
const WAIT_TICK_MS = 1_000;
const TICK_MS = 30_000;

/**
 * The shell shown beside an agent, and `show`, which picks one just opened: the one before stays
 * until it is listed. One opened past the most the view lists never is, so its own page shows.
 */
function usePicked(agent: ReadAgent, unlisted: number) {
  const { shells } = agent;
  const { picks, pick } = useDock(agent.card.id);
  const awaited = useRef<string | null>(null);
  const isListed = (id: string) => shells.some((shell) => shell.id === id);
  useEffect(() => {
    const id = awaited.current;
    if (id === null || (!isListed(id) && unlisted === 0)) return;
    awaited.current = null;
    if (!isListed(id)) navigate({ name: "shell", id });
  });
  const show = useCallback(
    (id: string) => {
      awaited.current = id;
      pick(id);
    },
    [pick],
  );
  return { picked: picks.find(isListed) ?? null, pick, show };
}

/** What a failed open says when it may have opened a shell all the same; no code is no answer. */
const UNSURE: ReadonlySet<unknown> = new Set([
  undefined,
  null,
  "unavailable",
  "server_unconfirmed",
]);

/** Opens shells beside an agent, one at a time, and hands each to `opened`. */
function useNewShell({ card }: ReadAgent, opened: (id: string) => void) {
  const actions = useShellActions();
  const lastRoom = useLastRoom();
  const attempt = useShellAttempts();
  const [opening, setOpening] = useState(false);
  // Kept while it isn't known whether it opened one: asked again as it was, it opens no second.
  const asked = useRef<{ key: string; how: HowOpened }>(undefined);
  const open = () => {
    if (opening) return;
    setOpening(true);
    const post = async () => {
      asked.current ??= {
        key: actions.newKey(),
        how: { linkedAgentId: card.id, theme: card.theme, ...lastRoom() },
      };
      const { key, how } = asked.current;
      const id = await actions.open(key, how).catch((error: unknown) => {
        if (!UNSURE.has(refusalOf(error).code)) asked.current = undefined;
        throw error;
      });
      asked.current = undefined;
      opened(id);
    };
    attempt("Opening a shell", card.name, post, () => undefined)
      .catch(() => undefined)
      .finally(() => setOpening(false));
  };
  return { opening, open };
}

/**
 * Hides the dock with `hide`. Someone typing in it goes back to the agent's terminal; focus
 * elsewhere in it goes to the button that shows it again.
 */
function hideDock(hide: () => void) {
  const active = document.activeElement;
  const typing = inTerminal(active);
  const room = active?.closest(".dock")?.parentElement;
  flushSync(hide);
  const agents = typing && room ? terminalInput(room) : null;
  (agents ?? room?.querySelector<HTMLElement>(".shells-button button"))?.focus();
}

/** Changes the shell shown with `change`. Someone typing in the one before goes on in the next. */
function changeShell(change: () => void) {
  const active = document.activeElement;
  const tabs = inTerminal(active) ? active?.closest(".dock, .agent-tabs") : null;
  flushSync(change);
  tabs?.querySelector<HTMLElement>(".terminal-host .xterm-helper-textarea")?.focus();
}

/** Which of `room`'s terminals is typed in; a tab's is the shell's when `shell` is picked. */
function typingIn(room: HTMLElement | null, shell: string | null): Typing {
  const active = document.activeElement;
  if (!inTerminal(active) || room?.contains(active) !== true) return null;
  if (active?.closest(".agent-tabs")) return shell === null ? "agent" : "shell";
  return active?.closest(".dock") ? "shell" : "agent";
}

export type AgentRoomProps = {
  agent: ReadAgent;
  size: SizeClass;
  /** Pins the clock its shells' waits are counted to. */
  now?: number | undefined;
};

/**
 * An agent's terminal with its shells: in a dock under it or beside it, or as tabs in a compact
 * window or with no room for two terminals.
 */
export const AgentRoom = (props: AgentRoomProps) => (
  <SizedRoom key={props.size === "compact" ? "compact" : "roomy"} {...props} />
);

/** The room at one kind of size: `useRoomLayout` hands one kind's on to the other's. */
function SizedRoom({ agent, size, now }: AgentRoomProps) {
  const { card, shells } = agent;
  const count = Math.max(agent.shellCount ?? 0, shells.length);
  const unlisted = count - shells.length;
  const { layout, arrange } = useDock(card.id);
  const { picked, pick, show } = usePicked(agent, unlisted);
  const waiting = shells.some(({ state }) => state === "creating" || state === "closing");
  const clock = useClock(waiting ? WAIT_TICK_MS : TICK_MS, now);
  const { pending, closedAt, onOffer } = useOffers(shells, show);
  const onClose = useShellClose(useShellAttempts());
  const { opening, open } = useNewShell(agent, show);

  const compact = size === "compact";
  const element = useRef<HTMLDivElement>(null);
  const touch = useWantsKeyBar();
  const place = { agentId: card.id, element, compact };
  const room = useRoomLayout(place, {
    typing: () => typingIn(element.current, picked),
    onSwap: (toTabs, typing, docked) => {
      const inDock = shownShell(shells, picked)?.id ?? null;
      if (toTabs) {
        if (typing === "shell") pick(inDock);
        // A person turning a phone looks at what they picked still.
        else if (typing === "agent" || !compact) pick(null);
        return inDock;
      }
      if (picked === null && docked !== null) pick(docked);
      return null;
    },
    onSwapped: (typing) => {
      const own = typing === "shell" ? ".dock" : ".docked-room-main";
      const pane = element.current?.querySelector(`${own}, .agent-tabs`);
      if (pane) terminalInput(pane)?.focus();
    },
  });
  const tabbed = compact || room?.fit === "tabs";
  const hidden = layout.hidden ?? size === "medium";
  const onNew = card.canOpenShell
    ? () => {
        if (!tabbed && hidden) arrange({ hidden: false });
        open();
      }
    : undefined;
  const toggle = () =>
    hidden ? arrange({ hidden: false }) : hideDock(() => arrange({ hidden: true }));

  const ids = shells.map(({ id }) => id);
  const tabs = tabbed ? [null, ...ids] : hidden ? [] : ids;
  const shown = tabbed ? picked : (shownShell(shells, picked)?.id ?? null);
  const step = (by: 1 | -1) => () => {
    const next = tabs[(tabs.indexOf(shown) + by + tabs.length) % tabs.length] ?? null;
    changeShell(() => pick(next));
  };
  useAppKey("shell.previous", tabs.length > 1 ? step(-1) : undefined);
  useAppKey("shell.next", tabs.length > 1 ? step(1) : undefined);
  useAppKey("shell.new", onNew);
  useAppKey("dock.toggle", tabbed ? undefined : toggle);

  const summary = summaryOf(agent);
  const ofShells = { shells, unlisted, picked, now: clock, closedAt, pending, onOffer, onNew };
  const well = { agent: summary, theme: card.theme, terminal: openTerminal(card) };
  const { position, expanded } = layout;
  const beside = room?.fit === "beside";
  const inTabs = () => (
    <AgentTabs
      {...ofShells}
      agent={summary}
      theme={card.theme}
      opening={opening}
      onPick={pick}
      terminal={<AgentWell {...well} />}
    />
  );
  const inDock = (only: Typing) => (
    <DockedRoom
      position={beside ? "right" : position}
      expanded={expanded}
      only={only}
      dock={
        hidden ? null : (
          <ShellDock
            {...ofShells}
            theme={card.theme}
            opening={opening}
            onPick={pick}
            onClose={onClose}
            position={position}
            onMove={
              beside
                ? undefined
                : () => arrange({ position: position === "right" ? "bottom" : "right" })
            }
            expanded={expanded}
            onExpand={() => arrange({ expanded: !expanded })}
            onHide={toggle}
          />
        )
      }
    >
      <AgentWell
        {...well}
        action={<ShellsButton count={count} shown={!hidden} onToggle={toggle} />}
      />
    </DockedRoom>
  );
  return (
    <div ref={element} className="agent-room" data-key-bar={touch || undefined}>
      {tabbed ? inTabs() : room !== null && inDock(room.only)}
    </div>
  );
}
