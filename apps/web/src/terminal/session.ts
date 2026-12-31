import { FitAddon } from "@xterm/addon-fit";
import { WebglAddon } from "@xterm/addon-webgl";
import { Terminal as Xterm } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { type Colours, MAX_ROWS, type TuiTheme } from "@bazhen/protocol/web";
import { terminalFontFamily } from "@bazhen/web-ui/font.ts";
import {
  type GridSize,
  type StreamEnv,
  type StreamStatus,
  type TerminalStream,
  openTerminalStream,
} from "../client/terminal-stream.ts";
import { type BarKey, barBytes, withCtrl } from "./bar-keys.ts";
import { type BufferText, bufferText } from "./buffer-text.ts";
import { type Copy, type Uncopied, takeWrites } from "./clipboard-write.ts";
import { readPrompt } from "./claude-prompt.ts";
import { guardClose } from "./close-guard.ts";
import { isDeliberate } from "./deliberate.ts";
import { keepF6, xtermPlatform } from "./f6.ts";
import { holdsTerminalFocus } from "./focus.ts";
import { defaultFontSize, isTouch } from "./font-size.ts";
import { holdPress } from "./hold-press.ts";
import { cellAt, holdToCopy } from "./hold-to-copy.ts";
import { holdToPaste } from "./hold-to-paste.ts";
import { closeNotice, pageNow } from "./install.ts";
import { type Follow, watchFollow } from "./follow.ts";
import { keepInputAtCursor, placeInputAtCursor, watchSize } from "./input-at-cursor.ts";
import { type KeyMap, matchKey } from "./keymap.ts";
import { type LeadOf, type LinkShown, attachLinks } from "./links.ts";
import { keepLastRoom } from "./last-room.ts";
import { pastedText } from "./pasted-text.ts";
import { FOCUS_IN, trackPresence } from "./presence.ts";
import { swallowAnswered } from "./queries.ts";
import { followRoom } from "./room.ts";
import { attachScrollInput } from "./scroll-input.ts";
import type { ClaudeTerminal } from "./say-to-claude.ts";
import type { TerminalSettings } from "./settings.ts";
import { EDGE_PX, type Sight, attachSight } from "./sight.ts";
import { scrollbackFor, startSnapshot } from "./snapshot.ts";
import { takeOnFocus } from "./take-on-focus.ts";
import { terminalTheme } from "./theme.ts";
import { type Typed, type TypedEarly, keepTyped, takeTyped } from "./typed-early.ts";
import { type TerminalKind, onAlternateScreen, wheelAction } from "./wheel.ts";
import { measureWidths } from "./widths.ts";

const MAX_COLS = 1000;
/** The daemon refuses a view of fewer. */
const MIN_CELLS = 2;

export interface SessionOptions {
  readonly terminalId: string;
  /** Read at each turn of the wheel. */
  readonly kind: () => TerminalKind;
  /** Whether what is typed before the view first attaches waits for that; read as it comes. */
  readonly keepsTyped: () => boolean;
  /** Read at each key, as it can change while the terminal is open. */
  readonly keyMap: () => KeyMap;
  /** The terminal set its program was started for, which it is drawn in whatever the page's. */
  readonly theme: TuiTheme;
  /** Whose colours it is drawn in, on that side of theirs. */
  readonly colours: Colours;
  readonly settings: TerminalSettings;
  /** Settles when a font the terminal opened without has arrived; null if it opened with it. */
  readonly lateFont: Promise<void> | null;
  /** Whether a close of the page asks first while Ctrl is down in it. */
  readonly guardsClose: boolean;
  /** Whether the device has a long press: on the cursor's line it pastes, elsewhere it copies. */
  readonly hasLongPress: boolean;
  /** Read at each write a program makes to the clipboard; null where the page has none. */
  readonly copy: () => Copy | null;
  /** Read at each link the pointer comes to. */
  readonly leadOf: LeadOf;
}

export interface SessionEvents {
  status(status: StreamStatus): void;
  geometry(size: GridSize): void;
  /** Something to say over the terminal, or null once it needs no saying. */
  notice(message: string | null): void;
  follow(now: Follow): void;
  sight(now: Sight): void;
  /** Whether the key bar's Ctrl is held for the next key. */
  ctrl(held: boolean): void;
  /** What a program copied that didn't reach the clipboard, until the next key or press. */
  uncopied(now: Uncopied | null): void;
  /** What there is to say of a link before it is opened. */
  link(now: LinkShown | null): void;
  /** A long press asks for its text, as it was then, with the place that was pressed. */
  text(taken: BufferText): void;
}

export interface Session {
  /** Scrolls to the newest output, and follows it again. */
  toLive(): void;
  /** Pans after the cursor again. */
  followCursor(): void;
  /** Copies what a program's copy left out of the clipboard. */
  copyAgain(): void;
  /** Opens the link that waits for its button. */
  openLink(): void;
  /** Its text as it is now. */
  text(): BufferText;
  /** Draws in another terminal set, on the same stream. */
  paint(theme: TuiTheme, colours: Colours): void;
  /** Takes the device's settings as they are now, on the same stream. */
  use(settings: TerminalSettings): void;
  /** Has a long press paste or copy, or not, as the device has one or lost it. */
  longPress(on: boolean): void;
  focus(): void;
  /** For a message to the Claude Code that runs in it. */
  readonly claude: ClaudeTerminal;
  /** Types a key of the key bar. */
  press(key: BarKey): void;
  /** Holds Ctrl for the next key sent, or lets it go. */
  holdCtrl(on: boolean): void;
  /**
   * Whether it is on the page: only then can it drive, and hold a WebGL context, which a page has
   * few of.
   */
  shown(now: boolean): void;
  close(): void;
}

/**
 * How long after a take the grid of the new size may still be on its way. A resize that fails sends
 * none, so a press isn't kept from the program for longer.
 */
export const GRID_ARRIVES_MS = 500;

export const NOT_SENT = "What you typed before this shell opened wasn't sent.";

/** Draws a terminal in `host` and sends what is typed in it. */
export function openSession(
  host: HTMLElement,
  env: StreamEnv,
  {
    terminalId,
    kind,
    keepsTyped,
    keyMap,
    theme,
    colours,
    settings,
    lateFont,
    guardsClose,
    hasLongPress,
    copy,
    leadOf,
  }: SessionOptions,
  events: SessionEvents,
): Session {
  let fontFamily = terminalFontFamily(settings.fontFamily);
  let fontSize = settings.fontSize ?? defaultFontSize();
  const term = new Xterm({
    theme: terminalTheme(theme, colours),
    fontFamily,
    fontSize,
    macOptionIsMeta: settings.optionIsMeta,
    // Bold is weight, not colour: bright white in light, or bright black in dark, is another
    // colour a program didn't ask for.
    drawBoldTextInBrightColors: false,
    allowProposedApi: true,
    cursorBlink: true,
    scrollback: scrollbackFor(null),
    // The only option for the scrollbar's width.
    overviewRuler: { width: EDGE_PX },
  });
  const fit = new FitAddon();
  term.loadAddon(fit);
  measureWidths(term);
  term.open(host);
  notAFormField(term);
  keepSelection(term);
  let dropRenderer = loadRenderer(term);
  swallowAnswered(term.parser);
  const screen = host.querySelector<HTMLElement>(".xterm-screen") ?? host;
  const releaseInput = keepInputAtCursor(term, screen, watchSize);
  const sight = attachSight(host, screen, term, fontSize, (now) => events.sight(now));

  const encoder = new TextEncoder();
  const decoder = new TextDecoder();
  const scroll = attachScrollInput(
    host,
    term,
    () =>
      wheelAction({
        mouseTracking: term.modes.mouseTrackingMode,
        alternate: onAlternateScreen(term),
        kind: kind(),
      }),
    (bytes) => stream?.report(bytes),
    sight,
  );
  // While a program has the mouse, Option-drag on a Mac selects text here, as Shift-drag does
  // elsewhere, and a click with Option sends it no arrow keys. Otherwise Option-drag selects a
  // block, and Option-click moves the cursor.
  term.onWriteParsed(() => {
    const taken = term.modes.mouseTrackingMode !== "none";
    term.options.macOptionClickForcesSelection = taken;
    term.options.altClickMovesCursor = !taken;
  });
  // Before anything else listens for the mouse on the host, which a long press is kept from.
  const hold =
    term.textarea === undefined
      ? null
      : holdToPaste(host, term.textarea, () => placeInputAtCursor(term, screen));
  hold?.want(hasLongPress);
  const holdText =
    term.textarea === undefined
      ? null
      : holdToCopy(host, term.textarea, {
          isGliding: () => scroll.gliding(),
          held(point) {
            const { cols, rows, buffer } = term;
            const grid = { cols, rows, top: buffer.active.viewportY };
            const at = cellAt(point, screen.getBoundingClientRect(), grid);
            if (at === null) return false;
            events.text(bufferText(buffer.active, { at }));
            return true;
          },
        });
  holdText?.want(hasLongPress);
  const links = attachLinks(host, term, {
    leadOf,
    hasMouse: () => term.modes.mouseTrackingMode !== "none",
    isMac: () => navigator.platform.startsWith("Mac"),
    shown: (now) => events.link(now),
  });
  const unfollow = watchFollow(term, (now) => {
    hold?.following(now.following);
    events.follow(now);
  });

  const measure = (): GridSize | null => {
    const room = sight.room() ?? fit.proposeDimensions();
    // NaN where the host has no size, under a `display: none` ancestor, say.
    if (room === undefined || !Number.isInteger(room.cols) || !Number.isInteger(room.rows)) {
      return null;
    }
    return {
      cols: Math.max(MIN_CELLS, Math.min(MAX_COLS, room.cols)),
      rows: Math.max(MIN_CELLS, Math.min(MAX_ROWS, room.rows)),
    };
  };
  const opened = measure();
  if (opened !== null) keepLastRoom(env, opened);
  const first = opened ?? { cols: term.cols, rows: term.rows };
  term.resize(first.cols, first.rows);
  /** Until the daemon says what size the terminal is, the grid is the size of the view's room. */
  let mirrored = false;
  let grid: GridSize | null = null;
  let attached = false;
  let driving = false;
  /** Whether what is being drawn is the screen a view opens on, not what the program prints now. */
  let isReplay = true;
  /** Whether this view drives since a moment ago, so the grid of its size may be on its way. */
  let justTook = false;
  /** Whether the grid isn't the size this view would ask for. */
  const isOtherSize = () => {
    const own = measure();
    return grid !== null && own !== null && (grid.cols !== own.cols || grid.rows !== own.rows);
  };
  /** Marks another view's grid of a size this one wouldn't ask for, which is drawn apart. */
  const setApart = () => host.toggleAttribute("data-apart", !driving && isOtherSize());
  const watch = () => {
    sight.watch(driving ? null : grid);
    setApart();
  };

  let stream: TerminalStream | null = null;
  let closed = false;
  /** Runs `step` at its place in the stream, unless the view has closed by then. */
  const inTurn = (step: () => void) =>
    term.write("", () => {
      if (!closed) step();
    });
  const room = followRoom(env, (size) => stream?.resize(size));
  room.measured(first);
  const holdsFocus = () => holdsTerminalFocus(term, document.activeElement);
  const writes = takeWrites(host, term.parser, {
    mayTake: () => driving && !isReplay && document.hasFocus() && holdsFocus(),
    hasMouse: () => term.modes.mouseTrackingMode !== "none",
    copy,
    uncopied: (now) => events.uncopied(now),
  });
  const presence = trackPresence(
    () => stream,
    () => term.modes.sendFocusMode,
    holdsFocus,
  );
  /** Asks to drive, if this view doesn't. */
  const takeOver = () => {
    // Told first, so that the terminal is resized once.
    const size = attached && !driving ? measure() : null;
    if (size !== null) stream?.resize(size);
    // Focus that came while the view didn't drive went unreported, so the program is told of it now.
    if (stream?.take() === true && term.modes.sendFocusMode && holdsFocus()) {
      presence.report(FOCUS_IN);
    }
  };
  const taking = takeOnFocus(host, term.textarea ?? host, env, {
    holdsFocus: () => document.hasFocus() && holdsFocus(),
    hasSelection: () => term.hasSelection(),
    inTurn,
    take: takeOver,
  });
  /**
   * A press on the ground beside the grid is one on the terminal, but xterm.js hears only those on
   * its own element. Selected text would keep the view from taking the terminal over.
   */
  const onGround = (press: MouseEvent) => {
    if (press.target !== host) return;
    press.preventDefault();
    if (!driving) term.clearSelection();
    term.focus();
  };
  host.addEventListener("mousedown", onGround);
  /** What is typed before the view first attaches; null from then on, or once that failed. */
  let early: TypedEarly | null = keepTyped(env);
  let isShown = true;
  let saysUnsent = false;
  /** The person has left the terminal, so what they typed is not to reach it behind their back. */
  const leaveEarly = () => {
    if (early?.isEmpty() === false) early.drop();
  };
  const unwatchPage = env.onVisibility(() => {
    if (!env.visible()) leaveEarly();
  });
  /** Whether `typed` waits for the view to attach. */
  const keepEarly = (typed: Typed) => {
    if (early === null || !keepsTyped()) return false;
    early.keep(typed);
    return true;
  };
  // In place of xterm.js's own listener, which reads a paste's text and never its links.
  const paste = (event: ClipboardEvent) => {
    event.preventDefault();
    event.stopImmediatePropagation();
    const text = pastedText(event);
    if (!keepEarly({ text, isPaste: true })) term.paste(text);
  };
  host.addEventListener("paste", paste, { capture: true });
  /** Sends what was typed before the view could take it, or says that it won't be. */
  const sendEarly = (typed: TypedEarly) => {
    const { all, isUntold } = typed.end();
    if (isUntold) {
      saysUnsent = true;
      events.notice(NOT_SENT);
    }
    if (!keepsTyped()) return;
    for (const { text, isPaste } of all) {
      if (isPaste === true) term.paste(text);
      else send(encoder.encode(text));
    }
  };
  stream = openTerminalStream(env, terminalId, first, {
    status(status) {
      if (status.kind === "reconnecting" || status.kind === "ended") {
        early?.drop();
        early = null;
      }
      // The snapshot is still being drawn as the view attaches.
      if (!attached && status.kind === "attached") {
        inTurn(() => {
          isReplay = false;
          if (early === null) return;
          const typed = early;
          early = null;
          sendEarly(typed);
        });
      }
      attached = status.kind === "attached";
      room.attached(attached);
      taking.attached(attached);
      if (status.kind === "attached") {
        if (status.driving && !driving) {
          justTook = true;
          env.setTimeout(() => {
            justTook = false;
          }, GRID_ARRIVES_MS);
        }
        driving = status.driving;
        watch();
      }
      events.status(status);
    },
    // Written in turn with the output, so each applies at its own place in the stream.
    snapshot: (historyLines) =>
      inTurn(() => {
        isReplay = true;
        scroll.stopGlide();
        startSnapshot(term, historyLines);
      }),
    output: (bytes) => term.write(bytes),
    geometry(size) {
      mirrored = true;
      inTurn(() => {
        term.resize(size.cols, size.rows);
        grid = size;
        watch();
      });
      events.geometry(size);
    },
    hiding: () => presence.hiding(),
    notice: (message) => events.notice(message),
  });

  let ctrl = false;
  const holdCtrl = (on: boolean) => {
    if (on === ctrl) return;
    ctrl = on;
    events.ctrl(on);
  };
  /**
   * Sends what the person did, which was what Ctrl was held for, and says whether it could be sent.
   */
  const send = (bytes: Uint8Array<ArrayBuffer>): boolean => {
    scroll.stopGlide();
    links.forget();
    if (keepEarly({ text: decoder.decode(bytes) })) {
      holdCtrl(false);
      return true;
    }
    takeOver();
    if (!stream.type(bytes)) return false;
    holdCtrl(false);
    taking.drop();
    if (saysUnsent) {
      saysUnsent = false;
      events.notice(null);
    }
    return true;
  };
  /**
   * Sends a key the person pressed that xterm.js didn't encode, which scrolls to the bottom as
   * one it did would.
   */
  const press = (text: string) => {
    if (term.options.scrollOnUserInput === true) term.scrollToBottom();
    send(encoder.encode(text));
  };
  if (term.textarea !== undefined) {
    takeTyped(term.textarea, (typed) => {
      if (early === null) return sendEarly(typed);
      if (early.isEmpty()) early = typed;
      else for (const each of typed.end().all) early.keep(each);
    });
  }
  const presses = holdPress(
    host,
    (pressed) => links.takes(pressed) || ((!driving || justTook) && isOtherSize()),
    () => taking.clicked(),
  );
  const pass = (data: string, bytes: Uint8Array<ArrayBuffer>) => {
    if (presses.holdsBack(data)) return;
    if (isDeliberate(data)) send(ctrl ? encoder.encode(withCtrl(data)) : bytes);
    else presence.report(data, bytes);
  };
  const typed = term.onData((data) => pass(data, encoder.encode(data)));
  // Only X10 mouse reports come this way, a character for each byte.
  const binary = term.onBinary((data) =>
    pass(
      data,
      Uint8Array.from(data, (c) => c.charCodeAt(0)),
    ),
  );
  term.attachCustomKeyEventHandler((event) => {
    const text = matchKey(event, keyMap());
    if (text === null) return true;
    press(text);
    event.preventDefault();
    return false;
  });
  const releaseF6 = keepF6(
    { window },
    holdsFocus,
    keyMap,
    () => xtermPlatform(navigator.platform, term.options.macOptionIsMeta === true),
    press,
  );

  const releaseClose = guardsClose
    ? guardClose({ window, document }, holdsFocus, () => events.notice(closeNotice(pageNow())))
    : () => {};

  // Focus leaving for anything but the bar, the soft keyboard closing say, ends what Ctrl was for.
  const left = ({ relatedTarget }: FocusEvent) => {
    if (!(relatedTarget instanceof Element && relatedTarget.closest(".key-bar"))) holdCtrl(false);
  };
  host.addEventListener("focusout", left);

  /** Whether the cell was measured in a font that has been replaced since. */
  let isStale = false;
  const refit = () => {
    // Off the page, so it has no room to pass on, and a font can't be measured.
    if (host.clientWidth === 0) return;
    if (isStale) {
      isStale = false;
      remeasure(term, fontFamily);
      sight.remeasure();
    }
    sight.draw();
    setApart();
    const size = measure();
    if (size === null) return;
    keepLastRoom(env, size);
    if (!mirrored) term.resize(size.cols, size.rows);
    room.measured(size);
  };
  const unwatch = watchSize(host, refit);
  const unwatchPixels = watchPixels(host, refit);
  void lateFont?.then(() => {
    if (closed) return;
    isStale = true;
    refit();
  });
  const unexpose = exposeForTests(terminalId, term, () => scroll.gliding());

  const close = () => {
    closed = true;
    unexpose();
    unwatch();
    unwatchPixels();
    unfollow();
    hold?.detach();
    holdText?.detach();
    links.detach();
    sight.detach();
    scroll.detach();
    room.stop();
    taking.detach();
    presses.detach();
    releaseF6();
    releaseClose();
    writes.release();
    host.removeEventListener("focusout", left);
    host.removeEventListener("mousedown", onGround);
    releaseInput();
    early?.drop();
    unwatchPage();
    host.removeEventListener("paste", paste, { capture: true });
    typed.dispose();
    binary.dispose();
    stream.close();
    dropRenderer();
    term.element?.remove();
    // xterm.js goes on parsing what it was given on a later timer: it is disposed after the last.
    term.write("", () => term.dispose());
  };
  return {
    toLive() {
      scroll.stopGlide();
      term.scrollToBottom();
    },
    followCursor: () => sight.followCursor(),
    copyAgain: writes.again,
    openLink: () => links.open(),
    text: () => bufferText(term.buffer.active),
    paint(next, drawnIn) {
      term.options.theme = terminalTheme(next, drawnIn);
    },
    use(next) {
      term.options.macOptionIsMeta = next.optionIsMeta;
      const family = terminalFontFamily(next.fontFamily);
      const size = next.fontSize ?? defaultFontSize();
      if (family === fontFamily && size === fontSize) return;
      fontFamily = family;
      fontSize = size;
      sight.ownFont(size);
      isStale = true;
      refit();
    },
    longPress(on) {
      hold?.want(on);
      holdText?.want(on);
    },
    focus: () => term.focus(),
    claude: {
      prompt: () => readPrompt(term),
      type: (text) => send(encoder.encode(text)),
      // Only so does it arrive as one piece of text.
      paste: (text) =>
        term.modes.bracketedPasteMode && send(encoder.encode(`\u001B[200~${text}\u001B[201~`)),
      onDrawn(drawn) {
        const parsed = term.onWriteParsed(drawn);
        return () => parsed.dispose();
      },
    },
    press: (key) =>
      press(
        barBytes(key, { keyMap: keyMap(), ctrl, appCursor: term.modes.applicationCursorKeysMode }),
      ),
    holdCtrl,
    shown(now) {
      presence.shown(now);
      isShown = now;
      if (!now) {
        // Once this turn is over, as React may hide a terminal and show it again in one.
        queueMicrotask(() => {
          if (!isShown) leaveEarly();
        });
        taking.drop();
        links.forget();
      }
      scroll.stopGlide();
      holdCtrl(false);
      dropRenderer();
      dropRenderer = now ? loadRenderer(term) : () => {};
      if (!now) return;
      if (isStale) refit();
      sight.shown();
    },
    close,
  };
}

/**
 * Measures the cell and draws every glyph again in `family`, which may be the one before, now that
 * its font has arrived. xterm.js measures only when its family changes, and the WebGL renderer would
 * keep the glyphs it drew in the fallback font, so the family is changed on the way.
 */
function remeasure(term: Xterm, family: string): void {
  term.options.fontFamily = "monospace";
  term.options.fontFamily = family;
  term.clearTextureAtlas();
}

/**
 * Calls `changed` each time `element` covers other device pixels, as it does at its own size once
 * the page is zoomed or its window moved to another screen. Safari can't tell: there, the view
 * finds out the next time its size changes.
 */
function watchPixels(element: Element, changed: () => void): () => void {
  const observer = new ResizeObserver(changed);
  try {
    observer.observe(element, { box: "device-pixel-content-box" });
  } catch {
    return () => {};
  }
  return () => observer.disconnect();
}

/**
 * WebGL where it draws correctly, xterm.js's DOM renderer otherwise. Under phone emulation WebGL
 * drew every glyph about twice too large while the DOM renderer was right, so a touch-first
 * device gets the DOM renderer. Returns what gives the context up.
 */
function loadRenderer(term: Xterm): () => void {
  if (isTouch()) return () => {};
  try {
    const webgl = new WebglAddon();
    let held = true;
    const drop = () => {
      if (!held) return;
      held = false;
      const canvases =
        term.element?.querySelectorAll<HTMLCanvasElement>(".xterm-screen > canvas") ?? [];
      const contexts = Array.from(canvases, (canvas) => canvas.getContext("webgl2"));
      webgl.dispose();
      // The addon leaves its context to the garbage collector, and it counts until then.
      for (const gl of contexts) gl?.getExtension("WEBGL_lose_context")?.loseContext();
    };
    webgl.onContextLoss(drop);
    term.loadAddon(webgl);
    return drop;
  } catch {
    // No WebGL in this browser: the DOM renderer is already drawing.
    return () => {};
  }
}

/**
 * xterm.js types through a hidden textarea, which iOS takes for a form field and offers to fill
 * with passwords, cards and addresses, and to correct and capitalise. xterm.js turns off
 * correction and spell checking; this turns off the rest a page can.
 */
function notAFormField(term: Xterm): void {
  const field = term.textarea;
  if (field === undefined) return;
  field.autocomplete = "off";
  field.autocapitalize = "none";
  field.setAttribute("autocorrect", "off");
  field.spellcheck = false;
}

/**
 * Keeps selected text selected while the pointer moves over a program that asks for every move:
 * xterm.js takes a move it reports for typing, which clears the selection. The program gets none
 * until the selection has gone. On the element xterm.js reports from, before it listens there
 * itself, so its links, which listen further in, still follow the pointer.
 */
function keepSelection(term: Xterm): void {
  term.element?.addEventListener("mousemove", (event) => {
    if (event.buttons === 0 && term.hasSelection()) event.stopImmediatePropagation();
  });
}

/**
 * For browser tests: each open terminal's screen as text and its colours, its grid, cursor and
 * font, and where it is scrolled to, whichever renderer draws.
 */
function exposeForTests(terminalId: string, term: Xterm, gliding: () => boolean): () => void {
  const views: Record<string, unknown> = Reflect.get(globalThis, "bazhenViews") ?? {};
  Reflect.set(globalThis, "bazhenViews", views);
  const buffer = term.buffer;
  const mine = {
    screen: () =>
      Array.from({ length: buffer.active.length }, (_, y) =>
        buffer.active.getLine(y)?.translateToString(true),
      ).join("\n"),
    grid: () => `${term.cols}x${term.rows}`,
    top: () => buffer.active.viewportY,
    gliding,
    font: () => term.options.fontSize,
    fontFamily: () => term.options.fontFamily,
    alternate: () => buffer.active.type === "alternate",
    cursor: () => [buffer.active.cursorX, buffer.active.cursorY],
    foregrounds: () => foregrounds(term),
  };
  views[terminalId] = mine;
  return () => {
    if (views[terminalId] === mine) delete views[terminalId];
  };
}

/**
 * Each colour the text on screen, not in its history, is written in, once, as the program named
 * it: `#rrggbb`, a palette index, or `default`.
 */
function foregrounds(term: Xterm): string[] {
  const buffer = term.buffer.active;
  const seen = new Set<string>();
  for (let y = buffer.viewportY; y < buffer.viewportY + term.rows; y++) {
    const line = buffer.getLine(y);
    for (let x = 0; x < (line?.length ?? 0); x++) {
      const cell = line?.getCell(x);
      if (cell === undefined || cell.getChars().trim() === "") continue;
      if (cell.isFgRGB()) seen.add(`#${cell.getFgColor().toString(16).padStart(6, "0")}`);
      else if (cell.isFgPalette()) seen.add(String(cell.getFgColor()));
      else seen.add("default");
    }
  }
  return [...seen];
}
