import type { Colours, TuiTheme } from "@bazhen/protocol/web";
import { terminalFont } from "@bazhen/web-ui/font.ts";
import type { GridSize, StreamEnv, StreamStatus } from "../client/terminal-stream.ts";
import type { BufferText } from "./buffer-text.ts";
import type { Copy, Uncopied } from "./clipboard-write.ts";
import { FOLLOWING, type Follow } from "./follow.ts";
import type { KeyMap } from "./keymap.ts";
import type { LeadOf, LinkShown } from "./links.ts";
import { type Recent, holdRecent } from "./recent.ts";
import { type Session, openSession } from "./session.ts";
import type { TerminalSettings } from "./settings.ts";
import { type Sight, WHOLE } from "./sight.ts";
import type { TerminalKind } from "./wheel.ts";

/** What the widget draws around a terminal's screen. */
export interface ViewState {
  readonly status: StreamStatus;
  readonly grid: GridSize | null;
  readonly notice: string | null;
  readonly follow: Follow;
  readonly sight: Sight;
  readonly ctrl: boolean;
  /** What a program copied that didn't reach the clipboard. */
  readonly uncopied: Uncopied | null;
  /** What there is to say of a link before it is opened. */
  readonly link: LinkShown | null;
}

export const OPENING: ViewState = {
  status: { kind: "connecting" },
  grid: null,
  notice: null,
  follow: FOLLOWING,
  sight: WHOLE,
  ctrl: false,
  uncopied: null,
  link: null,
};

export interface Look {
  readonly kind: TerminalKind;
  readonly theme: TuiTheme;
  /** Whether what is typed before it is first attached waits for that. */
  readonly keepsTyped: boolean;
  readonly colours: Colours;
  readonly keyMap: KeyMap;
  readonly settings: TerminalSettings;
  /** Whether the device has a long press: on the cursor's line it pastes, elsewhere it copies. */
  readonly hasLongPress: boolean;
  /** Puts a text in the device's clipboard; null where the page has none. */
  readonly copy: Copy | null;
  readonly leadOf: LeadOf;
  /** Shows the terminal's text for a long press, at the place that was pressed. */
  readonly showText: (taken: BufferText) => void;
}

/** What to show, and how. */
interface Shows {
  readonly terminalId: string;
  readonly generation: number;
  readonly look: Look;
  /** Whether a close of the page asks first while Ctrl is down in it. */
  readonly guardsClose: boolean;
}

/**
 * A terminal's view, which outlives the widget that shows it for as long as it is recent. Hidden,
 * it gives up the lease, and drives again only once it is shown and focused, clicked or typed in.
 */
export interface TerminalView {
  state(): ViewState;
  /** Calls `changed` after each change of state, until the returned stop. */
  subscribe(changed: () => void): () => void;
  look(now: Look): void;
  session(): Session | null;
  /** Takes it off the page. The widget that showed it calls this once. */
  hide(): void;
}

interface Held extends TerminalView {
  show(parent: HTMLElement): void;
  ended(): boolean;
  shown(): boolean;
  close(): void;
}

function openView(
  env: StreamEnv,
  { terminalId, look, guardsClose }: Omit<Shows, "generation">,
  gone: () => void,
): Held {
  const host = document.createElement("div");
  host.className = "terminal-host";
  host.dataset.terminalId = terminalId;
  let state = OPENING;
  let now = look;
  let session: Session | null = null;
  let closed = false;
  let shown = false;
  const watchers = new Set<() => void>();
  const change = (next: Partial<ViewState>) => {
    state = { ...state, ...next };
    for (const changed of watchers) changed();
  };
  const ended = () => state.status.kind === "ended";
  /** Opened once it is both on the page, to be measured there, and has its font. */
  let open: (() => void) | null = null;
  const font = terminalFont();
  void font.ready.then((inTime) => {
    open = () => {
      open = null;
      session = openSession(
        host,
        env,
        {
          terminalId,
          kind: () => now.kind,
          keepsTyped: () => now.keepsTyped,
          keyMap: () => now.keyMap,
          theme: now.theme,
          colours: now.colours,
          settings: now.settings,
          lateFont: inTime ? null : font.settled,
          guardsClose,
          hasLongPress: now.hasLongPress,
          copy: () => now.copy,
          leadOf: (address) => now.leadOf(address),
        },
        {
          status(status) {
            change(status.kind === "attached" ? { status } : { status, notice: null });
            if (ended() && !shown) gone();
          },
          geometry: (grid) => change({ grid }),
          notice: (notice) => change({ notice }),
          follow: (follow) => change({ follow }),
          sight: (sight) => change({ sight }),
          ctrl: (ctrl) => change({ ctrl }),
          uncopied: (uncopied) => change({ uncopied }),
          link: (link) => change({ link }),
          text: (taken) => now.showText(taken),
        },
      );
    };
    if (shown && !closed) open();
  });
  return {
    state: () => state,
    subscribe(changed) {
      watchers.add(changed);
      return () => void watchers.delete(changed);
    },
    look(next) {
      const { theme, colours, settings, hasLongPress } = now;
      now = next;
      if (next.theme !== theme || next.colours !== colours) {
        session?.paint(next.theme, next.colours);
      }
      if (next.settings !== settings) session?.use(next.settings);
      if (next.hasLongPress !== hasLongPress) session?.longPress(next.hasLongPress);
    },
    session: () => session,
    show(parent) {
      shown = true;
      parent.prepend(host);
      if (session === null) open?.();
      else session.shown(true);
    },
    hide() {
      shown = false;
      session?.shown(false);
      host.remove();
    },
    ended,
    shown: () => shown,
    close() {
      closed = true;
      session?.close();
    },
  };
}

const pools = new WeakMap<StreamEnv, Recent<Held>>();
/** The views on the page, by their terminals' ids. */
const onPage = new WeakMap<StreamEnv, Map<string, TerminalView>>();

/** The session of the terminal of `terminalId` where it is on the page and has one. */
export const shownSession = (env: StreamEnv, terminalId: string): Session | null =>
  onPage.get(env)?.get(terminalId)?.session() ?? null;

/**
 * Shows a terminal in `parent`: the view it was last shown in if that is still held, or a new one.
 * Hidden, one that has ended is closed, and any other held a while.
 */
export function showTerminal(
  env: StreamEnv,
  parent: HTMLElement,
  { terminalId, generation, look, guardsClose }: Shows,
): TerminalView {
  const recent = pools.get(env) ?? holdRecent<Held>(env);
  pools.set(env, recent);
  const key = `${terminalId}:${generation}`;
  // Its stream would follow the terminal to the program started in it since.
  recent.dropWhere((held) => held !== key && held.startsWith(`${terminalId}:`));
  const view =
    recent.take(key) ?? openView(env, { terminalId, look, guardsClose }, () => recent.drop(key));
  view.look(look);
  view.show(parent);
  const here = onPage.get(env) ?? new Map<string, TerminalView>();
  onPage.set(env, here);
  here.set(terminalId, view);
  return {
    ...view,
    hide() {
      view.hide();
      if (here.get(terminalId) === view) here.delete(terminalId);
      recent.keep(key, view);
      // Not yet: React may be mounting the same terminal again, as StrictMode does at once.
      queueMicrotask(() => {
        if (view.ended() && !view.shown()) recent.drop(key);
        recent.trim();
      });
    },
  };
}
