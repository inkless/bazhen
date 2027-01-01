import { use, useCallback, useEffect, useRef, useState, useSyncExternalStore } from "react";
import { flushSync } from "react-dom";
import { DetailsButton } from "../../shell/DetailsButton.tsx";
import { useAppKey } from "../../shell/keys/AppKeys.tsx";
import { PanelEdge, RoomContext, usePanel } from "../../shell/right-panel.tsx";
import { useProjectName } from "../../shell/project.tsx";
import { navigate } from "../../shell/router.tsx";
import { ScreenLine } from "../../shell/ScreenLine.tsx";
import type { SizeClass } from "../../shell/Shell.tsx";
import {
  focusShell,
  focusTerminal,
  inputOf,
  pressesNow,
  typeForShell,
} from "../../shell/terminal-focus.ts";
import type { TypeAhead } from "../../shell/type-ahead.ts";
import { AgentLabel, agentLabel } from "../../subjects/agent-name.tsx";
import { useChanges } from "../../subjects/changes.ts";
import { useAwaitShell, useDock } from "../../subjects/dock.ts";
import { refusalOf } from "../../subjects/refusal.ts";
import { type HowOpened, useShellActions } from "../../subjects/shells.ts";
import { useThemeChoice } from "../../subjects/theme.ts";
import { inTerminal, terminalInput } from "../../terminal/focus.ts";
import { useWantsKeyBar } from "../../terminal/KeyBar.tsx";
import { useLastRoom } from "../../terminal/last-room.ts";
import { useClock } from "../live.ts";
import { useShellAttempts, useShellClose } from "../shells/close.ts";
import { useOffers } from "../shells/offers.ts";
import { AgentHead } from "./AgentHead.tsx";
import { AgentTabs } from "./AgentTabs.tsx";
import { AgentWell, terminalToDraw } from "./AgentWell.tsx";
import { type ReadAgent, openTerminal, summaryOf } from "./agent.ts";
import { ChangesButton, changesLabel } from "./changes/ChangesButton.tsx";
import { ChangesPanel } from "./changes/ChangesPanel.tsx";
import { DockEdge } from "./DockEdge.tsx";
import { type Typing, useDockFit } from "./dock-fit.ts";
import { shownShell } from "./dock-shells.ts";
import { ShellDock } from "./ShellDock.tsx";
import { ShellsButton } from "./ShellsButton.tsx";
import "./dock.css";

/** How often a wait moves on while a shell opens or closes, and how often the clock does else. */
const WAIT_TICK_MS = 1_000;
const TICK_MS = 30_000;

/**
 * What opens a shell once there is one: called at the press, it is given the shell's id later.
 * `typed` is what is typed for it until then.
 */
type Opening = (typed?: TypeAhead) => (id: string) => void;

/**
 * The shell shown beside an agent, and `opens`, which shows one just opened and puts focus in its
 * terminal: the one before stays until it is listed.
 */
function usePicked({ card, shells }: ReadAgent) {
  const { picks, pick } = useDock(card.id);
  const awaitShell = useAwaitShell();
  const opens: Opening = useCallback(
    (typed) => {
      const since = pressesNow();
      return (id) => {
        typed?.for(id);
        awaitShell({ agentId: card.id, shellId: id, since });
        focusShell(id, { since });
      };
    },
    [awaitShell, card.id],
  );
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
  const pressed = useRef<{ typed: TypeAhead; opened: (id: string) => void }>(undefined);
  const open = () => {
    // Pressed again, it is the same shell still, which has what is typed from now on.
    const typed = typeForShell();
    pressed.current = { typed, opened: opens(typed) };
    if (opening) return;
    setOpening(true);
    const post = async () => {
      asked.current ??= {
        key: actions.newKey(),
        how: { linkedAgentId: card.id, ...lastRoom() },
      };
      const { key, how } = asked.current;
      const id = await actions.open(key, how).catch((error: unknown) => {
        if (!UNSURE.has(refusalOf(error).code)) asked.current = undefined;
        throw error;
      });
      asked.current = undefined;
      pressed.current?.opened(id);
    };
    attempt(
      "Opening a shell",
      <AgentLabel label={agentLabel(card, false)} />,
      post,
      () => undefined,
    )
      .catch(() => pressed.current?.typed.stop())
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

export type AgentRoomProps = {
  agent: ReadAgent;
  size: SizeClass;
  /** Pins the clock its shells' waits are counted to. */
  now?: number | undefined;
};

/**
 * An agent's terminal with its shells: in a dock under it or at its right, or over it with no room
 * for two terminals, and as tabs in a compact window.
 */
export const AgentRoom = (props: AgentRoomProps) => (
  <SizedRoom key={props.size === "compact" ? "compact" : "roomy"} {...props} />
);

/** The room at one kind of size: `useDockFit` hands one kind's on to the other's. */
function SizedRoom({ agent, size, now }: AgentRoomProps) {
  const { card, shells } = agent;
  const terminal = openTerminal(card);
  const { choice } = useThemeChoice();
  const scheme = useSyncExternalStore(choice.subscribe, choice.scheme);
  const theme = terminalToDraw(card.state, terminal) === null ? scheme : card.theme;
  const count = Math.max(agent.shellCount ?? 0, shells.length);
  const unlisted = count - shells.length;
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
  const fit = useDockFit(place, {
    typing: () => typingIn(element.current, picked),
    onSwap: (toTabs, typing, docked) => {
      const inDock = shownShell(shells, picked)?.id ?? null;
      if (toTabs) {
        // A person turning a phone looks at what they picked still.
        if (typing !== null) pick(typing === "shell" ? inDock : null);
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
  const room = use(RoomContext);
  const { hasHeight = false, only = null } = fit ?? {};
  // One on another computer has neither here: its folder isn't this computer's.
  const isRemote = card.remote !== null;
  const inRight = usePanel("changes", room, { hasHeight, isOff: isRemote });
  const { hasRoom, uncover } = inRight;
  const dock = usePanel("shells", room, {
    hasHeight,
    isUsual: size !== "medium",
    isOff: isRemote,
  });
  const changes = useChanges(card.id, agent.live?.activity?.value === "working", inRight.isShown);
  const panel = useRef<HTMLElement>(null);
  const reveal = () => {
    if (compact) uncover();
    else if (!dock.isSeen) dock.open();
  };
  useAwaited(agent, unlisted, compact || fit !== null ? reveal : null);
  const onNew = card.canOpenShell
    ? () => {
        reveal();
        open();
      }
    : undefined;
  const focusIn = (shell: string | null) => {
    if (shell !== null) return focusShell(shell);
    const id = terminal?.id;
    if (id !== undefined) focusTerminal(() => inputOf(id));
  };
  const shellsButton = useRef<HTMLButtonElement>(null);
  const changesButton = useRef<HTMLButtonElement>(null);
  /** Makes a `change` that leaves the agent's terminal in view, and puts focus in it. */
  const toAgent = (change: () => void, button = changesButton) => {
    flushSync(change);
    focusAgent(element.current, button.current);
  };
  /** Makes a `change` that leaves the dock in view, and puts focus in its terminal. */
  const toDock = (change: () => void) => {
    flushSync(change);
    const first = shownShell(shells, picked);
    if (first !== undefined) focusIn(first.id);
    else if (!dock.hasRoom) {
      element.current?.querySelector<HTMLElement>(".dock-new-slot button")?.focus();
    }
  };
  /** Leaves focus where it is, but for what the change hides. */
  const toggleChanges = () => {
    const had = document.activeElement;
    if (inRight.isSeen) {
      if (panel.current?.contains(had) === true) toAgent(inRight.close);
      else inRight.close();
      return;
    }
    const wasTyping = element.current?.contains(had) === true;
    flushSync(inRight.open);
    // Details may have had it, and have given their place to Changes.
    const isLost = had?.isConnected === false;
    if (hasRoom && isLost) focusAgent(element.current, changesButton.current);
    if (!hasRoom && (isLost || wasTyping)) panel.current?.focus();
  };
  /** A press of a button that hides the dock goes back to the agent, as its key does from a shell. */
  const toggle = (isPress: boolean) => {
    if (dock.isSeen) {
      const leaves = isPress || document.activeElement?.closest(".dock") != null;
      if (leaves) toAgent(dock.close, shellsButton);
      else dock.close();
      return;
    }
    toDock(reveal);
  };

  const ids = shells.map(({ id }) => id);
  const tabs = compact ? [null, ...ids] : dock.isShown ? ids : [];
  const shown = compact ? picked : (shownShell(shells, picked)?.id ?? null);
  const step = (by: 1 | -1) => () => {
    const next = tabs[(tabs.indexOf(shown) + by + tabs.length) % tabs.length] ?? null;
    flushSync(() => {
      if (compact || !dock.isSeen) uncover();
      pick(next);
    });
    focusIn(next);
  };
  useAppKey("shell.previous", tabs.length > 1 ? step(-1) : undefined);
  useAppKey("shell.next", tabs.length > 1 ? step(1) : undefined);
  useAppKey("shell.new", onNew);
  useAppKey("dock.toggle", compact || isRemote ? undefined : () => toggle(false));
  useAppKey("changes.toggle", isRemote ? undefined : toggleChanges);

  const projectNameOf = useProjectName();
  const summary = summaryOf(agent, projectNameOf(agent.card.project));
  const ofShells = { shells, unlisted, picked, now: clock, closedAt, pending, onOffer, onNew };
  const [drivenAt, setDrivenAt] = useState<HTMLElement | null>(null);
  const well = {
    agent: summary,
    theme,
    terminal,
    ...(!compact && { drivenAt }),
  };
  const isRight = dock.place === "right";
  const elsewhere = isRight ? "bottom" : "right";
  const fitsThere = isRight ? hasHeight : dock.hasWidth;
  const changesPanel = (
    <ChangesPanel
      agentId={card.id}
      agent={summary}
      terminalId={terminal?.id ?? null}
      onTerminal={() => {
        uncover();
        if (compact) pick(null);
        focusIn(null);
      }}
      data={changes.data}
      failure={changes.failure}
      isReading={changes.isReading}
      isFull={inRight.isFull}
      hasRoom={hasRoom}
      edge={inRight.isBeside && <PanelEdge panel="changes" />}
      onReload={changes.reload}
      onResize={inRight.resize}
      onHide={compact ? undefined : toggleChanges}
      ref={panel}
    />
  );
  const inTabs = () => (
    <AgentTabs
      {...ofShells}
      agent={summary}
      theme={theme}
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
        isRemote
          ? undefined
          : {
              label: changesLabel(changes.data),
              isPicked: inRight.isShown,
              onPick: inRight.open,
              panel: changesPanel,
            }
      }
    />
  );
  const inDock = () => (
    <>
      <div className="docked-room-main">
        <AgentWell {...well} />
      </div>
      {dock.isShown && (
        <ShellDock
          {...ofShells}
          theme={theme}
          opening={opening}
          onPick={pick}
          onOpen={focusIn}
          onClose={onClose}
          onLeave={(id) => focusNext(element.current, id)}
          place={dock.place}
          onMove={fitsThere ? () => toDock(() => dock.move(elsewhere, fitsThere)) : undefined}
          isFull={dock.isFull}
          hasRoom={dock.hasRoom}
          onResize={dock.resize && (() => toDock(() => dock.resize?.()))}
          edge={
            dock.isBeside && (isRight ? <PanelEdge panel="shells" /> : <DockEdge room={element} />)
          }
          onHide={() => toggle(true)}
        />
      )}
    </>
  );
  const line = (
    <ScreenLine theme={theme}>
      <AgentHead
        agent={summary}
        drivenRef={setDrivenAt}
        action={
          <>
            {!isRemote && (
              <>
                <ChangesButton
                  data={changes.data}
                  isShown={inRight.isSeen}
                  onToggle={toggleChanges}
                  ref={changesButton}
                />
                <ShellsButton
                  count={count}
                  shown={dock.isSeen}
                  onToggle={() => toggle(true)}
                  ref={shellsButton}
                />
              </>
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
      data-only={(dock.isBeside && !isRight && only) || undefined}
    >
      {compact ? inTabs() : fit !== null && inDock()}
    </div>
  );
  if (compact) return terminals;
  return (
    <>
      {line}
      {/* Before the terminal, as Tab goes on from their button, and a terminal keeps Tab. */}
      {inRight.isShown && changesPanel}
      {terminals}
    </>
  );
}
