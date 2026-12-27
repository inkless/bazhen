import { useCallback, useEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { DetailsButton } from "../../shell/DetailsButton.tsx";
import { useAppKey } from "../../shell/keys/AppKeys.tsx";
import { useProjectName } from "../../shell/project.tsx";
import { navigate } from "../../shell/router.tsx";
import { ScreenLine } from "../../shell/ScreenLine.tsx";
import type { SizeClass } from "../../shell/Shell.tsx";
import { SIZE_CLASS_FROM } from "../../shell/size.ts";
import { focusTerminal, inputOf, pressesNow } from "../../shell/terminal-focus.ts";
import { AgentLabel, agentLabel } from "../../subjects/agent-name.tsx";
import { useChanges } from "../../subjects/changes.ts";
import { useAwaitShell, useDock } from "../../subjects/dock.ts";
import { refusalOf } from "../../subjects/refusal.ts";
import { type HowOpened, useShellActions } from "../../subjects/shells.ts";
import { inTerminal, terminalInput } from "../../terminal/focus.ts";
import { useWantsKeyBar } from "../../terminal/KeyBar.tsx";
import { useLastRoom } from "../../terminal/last-room.ts";
import { useClock } from "../live.ts";
import { useShellAttempts, useShellClose } from "../shells/close.ts";
import { useOffers } from "../shells/offers.ts";
import { AgentHead } from "./AgentHead.tsx";
import { AgentTabs } from "./AgentTabs.tsx";
import { AgentWell } from "./AgentWell.tsx";
import { type ReadAgent, openTerminal, summaryOf } from "./agent.ts";
import { ChangesButton, changesLabel } from "./changes/ChangesButton.tsx";
import { ChangesPanel } from "./changes/ChangesPanel.tsx";
import { DockedRoom } from "./DockedRoom.tsx";
import { type Typing, useRoomLayout } from "./dock-fit.ts";
import { shownShell } from "./dock-shells.ts";
import { ShellDock } from "./ShellDock.tsx";
import { ShellsButton } from "./ShellsButton.tsx";

/** How often a wait moves on while a shell opens or closes, and how often the clock does else. */
const WAIT_TICK_MS = 1_000;
const TICK_MS = 30_000;

/** What opens a shell once there is one: called at the press, it is given the shell's id later. */
type Opening = () => (id: string) => void;

/**
 * The shell shown beside an agent, and `opens`, which shows one just opened and puts focus in its
 * terminal: the one before stays until it is listed.
 */
function usePicked({ card, shells }: ReadAgent) {
  const { picks, pick } = useDock(card.id);
  const awaitShell = useAwaitShell();
  const opens: Opening = useCallback(() => {
    const since = pressesNow();
    return (id) => {
      awaitShell({ agentId: card.id, shellId: id, since });
      focusTerminal(() => inputOf(id), { since });
    };
  }, [awaitShell, card.id]);
  const picked = picks.find((id) => shells.some((shell) => shell.id === id)) ?? null;
  return { picked, pick, opens };
}

/**
 * Calls `reveal` once the shell awaited here is listed, unless it is null as there is no room for
 * one yet. One past the most the view lists never is, so its own page shows.
 */
function useAwaited({ card, shells }: ReadAgent, unlisted: number, reveal: (() => void) | null) {
  const { awaited, settle } = useDock(card.id);
  useEffect(() => {
    if (awaited === null || reveal === null) return;
    const isListed = shells.some(({ id }) => id === awaited.shellId);
    if (!isListed && unlisted === 0) return;
    settle();
    if (isListed) reveal();
    else navigate({ name: "shell", id: awaited.shellId }, { since: awaited.since });
  });
}

/** What a failed open says when it may have opened a shell all the same; no code is no answer. */
const UNSURE: ReadonlySet<unknown> = new Set([
  undefined,
  null,
  "unavailable",
  "server_unconfirmed",
]);

/** Opens shells beside an agent, one at a time, and hands each to what `opens` gave. */
function useNewShell({ card }: ReadAgent, opens: Opening) {
  const actions = useShellActions();
  const lastRoom = useLastRoom();
  const attempt = useShellAttempts();
  const [opening, setOpening] = useState(false);
  // Kept while it isn't known whether it opened one: asked again as it was, it opens no second.
  const asked = useRef<{ key: string; how: HowOpened }>(undefined);
  const open = () => {
    if (opening) return;
    setOpening(true);
    const opened = opens();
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
    attempt(
      "Opening a shell",
      <AgentLabel label={agentLabel(card, false)} />,
      post,
      () => undefined,
    )
      .catch(() => undefined)
      .finally(() => setOpening(false));
  };
  return { opening, open };
}

/** Puts focus in the agent's terminal in `room`, its dock hidden, or on `button` if it has none. */
function focusAgent(room: HTMLElement | null, button: HTMLElement | null) {
  const agents = room && terminalInput(room);
  if (agents !== null) focusTerminal(() => agents);
  else button?.focus();
}

/** Puts focus in what `room` shows once its shell `closed` has gone: the next, or the agent's. */
function focusNext(room: HTMLElement | null, closed: string) {
  // React Aria hands a closed tab's focus on to the next tab, after the terminal has it.
  const active = document.activeElement;
  if (active instanceof HTMLElement && active.matches("[role=tab]")) active.blur();
  focusTerminal(() => {
    const shells = room?.querySelector(".dock, .agent-tabs");
    const next = shells?.querySelector<HTMLElement>(".terminal-host");
    if (next) return next.dataset.terminalId === closed ? null : terminalInput(next);
    const own = shells?.querySelector("[role=tab]")
      ? null
      : room?.querySelector(".docked-room-main");
    return own ? terminalInput(own) : null;
  });
}

/** Which of `room`'s terminals is typed in; a tab's is the shell's when `shell` is picked. */
function typingIn(room: HTMLElement | null, shell: string | null): Typing {
  const active = document.activeElement;
  if (!inTerminal(active) || room?.contains(active) !== true) return null;
  if (active?.closest(".agent-tabs")) return shell === null ? "agent" : "shell";
  return active?.closest(".dock") ? "shell" : "agent";
}

/**
 * What an agent changed in the code: shown beside its terminal, in its place where there isn't the
 * room for both, or as a tab in a compact window.
 */
function useChangesPanel({ card, live }: ReadAgent, compact: boolean) {
  const changes = useChanges(card.id, live?.activity?.value === "working");
  const { shown, show } = changes;
  const body = useRef<HTMLDivElement>(null);
  const panel = useRef<HTMLElement>(null);
  const isRoomy = () => !compact && (body.current?.clientWidth ?? 0) >= SIZE_CLASS_FROM.expanded;
  const isCovering = shown === "full" || shown === "cramped";
  useEffect(() => {
    const element = body.current;
    if (element === null || shown !== "cramped") return undefined;
    const observer = new ResizeObserver(() => {
      if (element.clientWidth >= SIZE_CLASS_FROM.expanded) show("half");
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, [shown, show]);
  return {
    changes,
    body,
    panel,
    /** Whether they are in the terminals' place. */
    isCovering,
    /** Shows it as there is room for, and answers whether that hides the terminals. */
    open: () => {
      const next = isRoomy() ? "half" : "cramped";
      flushSync(() => show(next));
      return next === "cramped";
    },
    /** Shows the terminals again, if it hides them: beside it where there is the room. */
    uncover: () => {
      if (compact) show("hidden");
      else if (isCovering) show(isRoomy() ? "half" : "hidden");
    },
  };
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
  const { picked, pick, opens } = usePicked(agent);
  const waiting = shells.some(({ state }) => state === "creating" || state === "closing");
  const clock = useClock(waiting ? WAIT_TICK_MS : TICK_MS, now);
  const { pending, closedAt, onOffer } = useOffers(shells, opens);
  const onClose = useShellClose(useShellAttempts());
  const { opening, open } = useNewShell(agent, opens);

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
  const {
    changes,
    body,
    panel,
    isCovering: isCovered,
    open: openChanges,
    uncover,
  } = useChangesPanel(agent, compact);
  const reveal = () => {
    uncover();
    if (!tabbed && hidden) arrange({ hidden: false });
  };
  useAwaited(agent, unlisted, tabbed || room !== null ? reveal : null);
  const onNew = card.canOpenShell
    ? () => {
        reveal();
        open();
      }
    : undefined;
  const focusIn = (shell: string | null) => {
    const id = shell ?? openTerminal(card)?.id;
    if (id !== undefined) focusTerminal(() => inputOf(id));
  };
  const shellsButton = useRef<HTMLButtonElement>(null);
  const changesButton = useRef<HTMLButtonElement>(null);
  /** Leaves focus where it is, but for what the change hides. */
  const toggleChanges = () => {
    const had = document.activeElement;
    if (changes.shown === "hidden") {
      const wasTyping = element.current?.contains(had) === true;
      if (openChanges() && wasTyping) panel.current?.focus();
      return;
    }
    const leaves = panel.current?.contains(had) === true;
    flushSync(() => changes.show("hidden"));
    if (leaves) focusAgent(element.current, changesButton.current);
  };
  /** A press of a button that hides the dock goes back to the agent, as its key does from a shell. */
  const toggle = (isPress: boolean) => {
    if (!hidden && !isCovered) {
      const leaves = isPress || document.activeElement?.closest(".dock") != null;
      flushSync(() => arrange({ hidden: true }));
      if (leaves) focusAgent(element.current, shellsButton.current);
      return;
    }
    flushSync(reveal);
    const first = shownShell(shells, picked);
    if (first !== undefined) focusIn(first.id);
  };

  const ids = shells.map(({ id }) => id);
  const tabs = tabbed ? [null, ...ids] : hidden ? [] : ids;
  const shown = tabbed ? picked : (shownShell(shells, picked)?.id ?? null);
  const step = (by: 1 | -1) => () => {
    const next = tabs[(tabs.indexOf(shown) + by + tabs.length) % tabs.length] ?? null;
    flushSync(() => {
      uncover();
      pick(next);
    });
    focusIn(next);
  };
  useAppKey("shell.previous", tabs.length > 1 ? step(-1) : undefined);
  useAppKey("shell.next", tabs.length > 1 ? step(1) : undefined);
  useAppKey("shell.new", onNew);
  useAppKey("dock.toggle", tabbed ? undefined : () => toggle(false));
  useAppKey("changes.toggle", toggleChanges);

  const projectNameOf = useProjectName();
  const summary = summaryOf(agent, projectNameOf(agent.card.project));
  const ofShells = { shells, unlisted, picked, now: clock, closedAt, pending, onOffer, onNew };
  const [drivenAt, setDrivenAt] = useState<HTMLElement | null>(null);
  const well = {
    agent: summary,
    theme: card.theme,
    terminal: openTerminal(card),
    ...(!compact && { drivenAt }),
  };
  const { position, expanded } = layout;
  const beside = room?.fit === "beside";
  const changesPanel = (
    <ChangesPanel
      agentId={card.id}
      agent={summary.label}
      data={changes.data}
      failure={changes.failure}
      isReading={changes.isReading}
      isFull={isCovered}
      onReload={changes.reload}
      onResize={compact ? undefined : () => changes.show(isCovered ? "half" : "full")}
      onHide={compact ? undefined : toggleChanges}
      ref={panel}
    />
  );
  const inTabs = () => (
    <AgentTabs
      {...ofShells}
      agent={summary}
      theme={card.theme}
      opening={opening}
      onPick={(id) => {
        uncover();
        pick(id);
      }}
      onOpen={focusIn}
      onClose={onClose}
      onLeave={(id) => focusNext(element.current, id)}
      terminal={<AgentWell {...well} />}
      changes={
        compact
          ? {
              label: changesLabel(changes.data),
              isPicked: changes.shown !== "hidden",
              onPick: openChanges,
              panel: changesPanel,
            }
          : undefined
      }
      isOnlyLine={compact}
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
            onOpen={focusIn}
            onClose={onClose}
            onLeave={(id) => focusNext(element.current, id)}
            position={position}
            onMove={
              beside
                ? undefined
                : () => arrange({ position: position === "right" ? "bottom" : "right" })
            }
            expanded={expanded}
            onExpand={() => arrange({ expanded: !expanded })}
            onHide={() => toggle(true)}
          />
        )
      }
    >
      <AgentWell {...well} />
    </DockedRoom>
  );
  const line = (
    <ScreenLine theme={card.theme}>
      <AgentHead
        agent={summary}
        drivenRef={setDrivenAt}
        action={
          <>
            <ChangesButton
              data={changes.data}
              shown={changes.shown}
              onToggle={toggleChanges}
              ref={changesButton}
            />
            {!tabbed && (
              <ShellsButton
                count={count}
                shown={!hidden && !isCovered}
                onToggle={() => toggle(true)}
                ref={shellsButton}
              />
            )}
            <DetailsButton />
          </>
        }
      />
    </ScreenLine>
  );
  const terminals = (
    <div
      ref={element}
      className="agent-room"
      data-agent={card.id}
      data-key-bar={touch || undefined}
    >
      {tabbed ? inTabs() : room !== null && inDock(room.only)}
    </div>
  );
  if (compact) return terminals;
  return (
    <>
      {line}
      <div ref={body} className="agent-body" data-changes={isCovered ? "full" : changes.shown}>
        {terminals}
        {changes.shown !== "hidden" && changesPanel}
      </div>
    </>
  );
}
