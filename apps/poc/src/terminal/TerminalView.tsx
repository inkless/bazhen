import { useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { FitAddon } from "@xterm/addon-fit";
import { Unicode11Addon } from "@xterm/addon-unicode11";
import { WebglAddon } from "@xterm/addon-webgl";
import { Terminal as Xterm } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import {
  MAX_ROWS,
  parseJson,
  StreamServerFrame,
  withoutEventReports,
  type StreamClientFrame,
  type TuiTheme,
} from "@bazhen/protocol/web";
import { Heartbeat, PING_EVERY_MS } from "./heartbeat.ts";
import { barBytes, keyBar, withCtrl, type BarTarget } from "./bar-keys.ts";
import { guardClose } from "./close-guard.ts";
import { keepF6, xtermPlatform } from "./f6.ts";
import { holdsTerminalFocus } from "./focus.ts";
import { keepInputAtCursor, watchSize } from "./input-at-cursor.ts";
import { swallowAnswered } from "./queries.ts";
import { closeNotice, offersInstall, pageNow, thisPlatform } from "../install.ts";
import { isApple } from "@bazhen/web-ui/keys.ts";
import { matchKey } from "./keymap.ts";
import { statusText, type Status } from "./status.ts";
import { Backoff } from "./reconnect.ts";
import { PAGE_PROTOCOL, checkBuild, daemonKeys } from "../api.ts";
import {
  onAlternateScreen,
  scrollbackFor,
  startSnapshot,
  wheelAction,
  type TerminalKind,
} from "./scroll.ts";
import { attachScrollInput } from "./scroll-input.ts";
import { terminalFont, terminalFontFamily } from "@bazhen/web-ui/font.ts";
import { loadSettings, type TerminalSettings } from "./settings.ts";
import { deviceStorage } from "../storage.ts";
import { attachTakeover } from "./takeover.ts";
import { terminalTheme } from "./theme.ts";
import { LiveStatus } from "@bazhen/web-ui/LiveStatus.tsx";

interface Report {
  readonly status: Status;
  /** Something that went wrong without ending the view. */
  readonly notice: string | null;
}

/** One terminal's real screen, interactive, as foundation-design §5.9 sets it out. */
export function TerminalView({
  terminalId,
  kind,
  theme,
}: {
  terminalId: string;
  kind: TerminalKind;
  /** The terminal set its program was started for, which it is drawn in whatever the page's. */
  theme: TuiTheme;
}) {
  const host = useRef<HTMLDivElement>(null);
  const [report, setReport] = useState<Report>({ status: { kind: "connecting" }, notice: null });
  const daemon = useSyncExternalStore(daemonKeys.subscribe, daemonKeys.read);
  const settings = useMemo(
    () => loadSettings(deviceStorage, isApple(navigator.userAgent), daemon),
    [daemon],
  );
  // keys.toml can arrive or change while the terminal is open; its keys apply with no reconnect.
  const latest = useRef(settings);
  useEffect(() => {
    latest.current = settings;
  }, [settings]);

  useEffect(() => {
    const element = host.current;
    if (element === null) return undefined;
    const current = () => latest.current;
    let live = true;
    let teardown: (() => void) | undefined;
    const font = terminalFont();
    void font.ready.then((inTime) => {
      const late = inTime ? null : font.settled;
      if (live) teardown = connect(element, terminalId, kind, theme, current, late, setReport);
    });
    return () => {
      live = false;
      teardown?.();
    };
  }, [terminalId, kind, theme]);

  const { status, notice } = report;
  const problem = settings.problem;
  return (
    <section aria-label="terminal" className="terminal">
      {status.kind === "ended" ? (
        <p role="alert">{status.message}</p>
      ) : (
        <>
          <p aria-hidden>{statusText(status)}</p>
          <LiveStatus text={statusText(status)} />
        </>
      )}
      {problem !== null && <p role="status">{problem}</p>}
      {notice !== null && <p role="status">{notice}</p>}
      <div
        ref={host}
        className="terminal-host"
        // xterm.js paints whole rows; the strip below the last one is the host's, in the set's bg.
        data-terminal={theme}
      />
    </section>
  );
}

/**
 * Renders the terminal's stream into `element` and sends what the user types while this view
 * drives. Returns the teardown.
 */
function connect(
  element: HTMLElement,
  terminalId: string,
  kind: TerminalKind,
  theme: TuiTheme,
  /** The settings now: those read as it opens apply for its life, and its keys as each is typed. */
  settings: () => TerminalSettings,
  /** Settles when a font the terminal opened without has arrived, or null if it opened with it. */
  lateFont: Promise<void> | null,
  onReport: (report: Report) => void,
) {
  const opened = settings();
  const family = terminalFontFamily(opened.fontFamily);
  const term = new Xterm({
    theme: terminalTheme(theme),
    fontFamily: family,
    // Bold is weight, not colour: bright white in light, or bright black in dark, is another
    // colour a program didn't ask for.
    drawBoldTextInBrightColors: false,
    allowProposedApi: true,
    cursorBlink: true,
    macOptionIsMeta: opened.optionIsMeta,
    scrollback: scrollbackFor(),
  });
  const fit = new FitAddon();
  term.loadAddon(fit);
  term.loadAddon(new Unicode11Addon());
  term.unicode.activeVersion = "11";
  term.open(element);
  const screen = element.querySelector(".xterm-screen");
  const releaseInput = screen === null ? () => {} : keepInputAtCursor(term, screen, watchSize);
  notAFormField(term);
  loadRenderer(term);
  const measureViewport = () => {
    const dimensions = fit.proposeDimensions();
    if (dimensions === undefined) return undefined;
    const { cols, rows } = dimensions;
    // NaN where the host has no size, under a display: none ancestor, say.
    if (!Number.isInteger(cols) || !Number.isInteger(rows)) return undefined;
    return { cols: Math.max(2, Math.min(1000, cols)), rows: Math.max(2, Math.min(MAX_ROWS, rows)) };
  };
  let viewport = measureViewport() ?? { cols: term.cols, rows: term.rows };
  /**
   * Whether the daemon has said what size the terminal is. Until it has, the grid is the size of
   * the view's pane, and only from then the daemon's, which may be another view's.
   */
  let mirrored = false;
  const fitPaneUntilMirrored = () => {
    if (!mirrored) term.resize(viewport.cols, viewport.rows);
  };
  fitPaneUntilMirrored();
  swallowAnswered(term.parser);

  let status: Status = { kind: "connecting" };
  let notice: string | null = null;
  const report = (next: Partial<Report>) => {
    status = next.status ?? status;
    notice = next.notice === undefined ? notice : next.notice;
    onReport({ status, notice });
  };
  report({});

  const encoder = new TextEncoder();
  const backoff = new Backoff();
  let heartbeat = new Heartbeat();
  let ws: WebSocket | undefined;
  let attached = false;
  let driving = false;
  /**
   * Whether the user engaged this view and its lease is on its way: what it types meanwhile is
   * sent, and the daemon applies it under the epoch the engage is granted, since frames on one
   * socket are applied in order.
   */
  let claiming = false;
  /** Whether another view drives, and the name of the device it is on, when it is on one. */
  let driven = false;
  let driverDevice: string | undefined;
  /** This view's latest attachment and its token, which a reattach names so the daemon ends it. */
  let previous: { attachmentId: string; token: string } | undefined;
  /** Whether this view is coming back from a lost socket. */
  let returning = false;
  /** The latest lease epoch. */
  let epoch: number | undefined;
  let wantsToDrive = false;
  const alternate = () => onAlternateScreen(term);
  let over = false;
  let retry: ReturnType<typeof setTimeout> | undefined;
  const unhook = exposeForTests(terminalId, term, alternate, () => scroll.gliding());

  const send = (frame: StreamClientFrame) => {
    if (ws?.readyState === WebSocket.OPEN) ws.send(JSON.stringify(frame));
  };
  /** What it types from now on counts only under this epoch (§4.3). */
  const declare = () => {
    if (attached && epoch !== undefined) send({ type: "epoch", epoch });
  };
  const askForLease = () => {
    if (attached) send({ type: "engage" });
    else wantsToDrive = true;
  };
  const engage = () => {
    askForLease();
    if (attached) claiming = true;
  };
  /**
   * Input goes only from the driver, or from a view the user engaged while its lease is on its
   * way. Anything else is dropped; a keystroke also asks for the lease, but what is typed until
   * it comes is still dropped, and a focus or mouse report or a scroll never asks (§4.3).
   */
  const input = (bytes: Uint8Array<ArrayBuffer>, keystroke: boolean): boolean => {
    if ((driving || claiming) && ws?.readyState === WebSocket.OPEN) {
      ws.send(bytes);
      return true;
    }
    if (keystroke) askForLease();
    return false;
  };
  const leaseStatus = (): Status => {
    if (driving) return { kind: "driving" };
    return driven ? { kind: "taken", device: driverDevice } : { kind: "viewing" };
  };
  const end = (message: string) => {
    over = true;
    ws?.close();
    report({ status: { kind: "ended", message } });
  };

  /** The socket is gone, or as good as: reattach without waiting for it to say so. */
  const lost = (socket: WebSocket) => {
    if (ws !== socket || over) return;
    scroll.stopGlide();
    ws = undefined;
    attached = driving = driven = claiming = false;
    returning = true;
    report({ status: { kind: "reconnecting" }, notice: null });
    retry = setTimeout(open, backoff.next());
  };

  const open = () => {
    const socket = new WebSocket(
      `${location.origin.replace("http", "ws")}/v1/terminals/${terminalId}/stream`,
    );
    ws = socket;
    epoch = undefined;
    heartbeat = new Heartbeat();
    socket.binaryType = "arraybuffer";
    let requested = viewport;
    socket.addEventListener("open", () => {
      requested = viewport;
      const { cols, rows } = requested;
      send({
        type: "hello",
        protocolId: PAGE_PROTOCOL,
        mode: "interactive",
        cols,
        rows,
        resumes: previous,
      });
    });
    socket.addEventListener("message", (e: MessageEvent<ArrayBuffer | string>) => {
      if (ws !== socket) return;
      if (heartbeat.heard() && status.kind === "checking") report({ status: leaseStatus() });
      if (typeof e.data !== "string") {
        term.write(new Uint8Array(e.data));
        return;
      }
      const frame = StreamServerFrame.safeParse(parseJson(e.data));
      if (!frame.success) {
        // Another build's daemon may word its refusal in a way this page can't read.
        checkBuild().catch(() => undefined);
        return end("The daemon sent a frame this page can't read.");
      }
      const f = frame.data;
      if (f.type === "snapshot_start") {
        // The view is redrawn from the top: a glide would carry on through the new screen.
        scroll.stopGlide();
        term.write("", () => startSnapshot(term, f));
      } else if (f.type === "geometry") {
        mirrored = true;
        term.write("", () => term.resize(f.cols, f.rows));
      } else if (f.type === "snapshot_end") backoff.reset();
      else if (f.type === "attached") {
        attached = true;
        if (requested !== viewport) send({ type: "resize", ...viewport });
        declare();
        // A view focused before its socket opened saw no focus event to claim the lease with.
        // One coming back from a lost socket doesn't take the lease from a view that took it
        // meanwhile: only the user's next deliberate input does.
        const claims = wantsToDrive || holdsTerminalFocus(term, document.activeElement);
        if (claims && !(returning && driven)) engage();
        wantsToDrive = returning = false;
        const token = f.resumeToken;
        previous = token === undefined ? undefined : { attachmentId: f.attachmentId, token };
      } else if (f.type === "lease") {
        epoch = f.epoch;
        declare();
        driving = f.driver;
        claiming = false;
        driven = f.driven === true;
        driverDevice = f.driverDevice;
        report({ status: leaseStatus() });
      } else if (f.type === "notice") report({ notice: f.message });
      else if (f.type === "error") {
        // Refused as another build's page: the app's alert says so at once, rather than at the
        // event stream's next reconnect.
        checkBuild().catch(() => undefined);
        end(`The daemon refused this view: ${f.message}`);
      } else if (f.type === "closed") end("The terminal has closed.");
      // The daemon closes the socket next; its close is what reattaches.
      else if (f.type === "ended") report({ status: { kind: "reconnecting" } });
    });
    socket.addEventListener("close", () => lost(socket));
  };
  open();
  // A dead socket's close can take minutes to fire, so missed pongs reattach without it.
  const beating = setInterval(() => {
    const socket = ws;
    if (socket?.readyState !== WebSocket.OPEN || !attached) return;
    const beat = heartbeat.beat();
    if (beat === "dead") {
      lost(socket);
      socket.close();
      return;
    }
    // Keys typed now may go nowhere; say so.
    if (beat === "late" && driving) report({ status: { kind: "checking" } });
    send({ type: "ping" });
  }, PING_EVERY_MS);
  const shown = () => {
    if (document.visibilityState === "visible") heartbeat.resumed();
  };
  document.addEventListener("visibilitychange", shown);

  const bar = keyBar();
  /**
   * Sends a keystroke, with the bar's Ctrl if it is armed for this view, and releases Ctrl once the
   * key is sent. A key that only takes the lease leaves it armed for the key the user sends next.
   * `fromUser` is a key the user pressed that xterm.js didn't encode (a bound key, the bar's, F6):
   * it scrolls to the bottom as typed input does. What `onData` hands over is not that: xterm.js
   * has already scrolled for what was typed, and must not for the replies it makes on its own.
   */
  const keystroke = (text: (ctrl: boolean) => string, fromUser: boolean) => {
    // A key, typed or from the bar, ends a glide, as on a phone, before it reaches the program.
    scroll.stopGlide();
    if (fromUser && term.options.scrollOnUserInput) term.scrollToBottom();
    const ctrl = bar.target() === target && bar.ctrl();
    if (input(encoder.encode(text(ctrl)), true) && ctrl) bar.takeCtrl();
  };
  term.attachCustomKeyEventHandler((event) => {
    const text = matchKey(event, settings().keyMap);
    if (text === null) return true;
    // Bound, it is the key an armed Ctrl was for, though it has no Ctrl form of its own.
    keystroke(() => text, true);
    event.preventDefault();
    return false;
  });
  const clipped = () => !driving && (term.cols > viewport.cols || term.rows > viewport.rows);
  const route = () =>
    clipped()
      ? "local"
      : wheelAction({
          mouseTracking: term.modes.mouseTrackingMode !== "none",
          alternate: alternate(),
          kind,
        });
  const scroll = attachScrollInput(element, term, route, (bytes) => input(bytes, false), clipped);
  const target: BarTarget = {
    kind,
    press: (key) =>
      keystroke(
        (ctrl) =>
          barBytes(key, {
            keyMap: settings().keyMap,
            ctrl,
            appCursor: term.modes.applicationCursorKeysMode,
          }),
        true,
      ),
    focus: () => term.focus(),
    holdsFocus: () => holdsTerminalFocus(term, document.activeElement),
  };
  const unregister = bar.register(target);
  const unkeepF6 = keepF6(
    { window },
    () => target.holdsFocus(),
    () => settings().keyMap,
    () => xtermPlatform(navigator.platform, term.options.macOptionIsMeta === true),
    (text) => keystroke(() => text, true),
  );
  const unguard = offersInstall(thisPlatform())
    ? guardClose(
        { window, document },
        () => target.holdsFocus(),
        // Read on use: a tab Chrome moves into the app's window as it installs keeps this view.
        () => report({ notice: closeNotice(pageNow()) }),
      )
    : () => {};
  const typed = term.onData((data) => {
    // The bar's Ctrl, armed for the next key, applies to a letter typed on the soft keyboard.
    if (withoutEventReports(data) !== "")
      keystroke((ctrl) => (ctrl ? withCtrl(data) : data), false);
    else input(encoder.encode(data), false);
  });
  // Only X10 mouse reports come this way.
  const binary = term.onBinary((data) => input(latin1(data), false));
  const measure = () => {
    const next = measureViewport();
    if (!next || (next.cols === viewport.cols && next.rows === viewport.rows)) return;
    viewport = next;
    if (attached) send({ type: "resize", ...viewport });
    else fitPaneUntilMirrored();
  };
  const observer = new ResizeObserver(measure);
  observer.observe(element);
  const detachTakeover = attachTakeover(element, engage, () => term.focus());
  // The bar types into the terminal the user last touched, not one the window's focus reached.
  const aim = () => bar.engaged(target);
  element.addEventListener("pointerdown", aim);
  element.addEventListener("focusin", aim);
  // Focus leaving for anything but the bar, the soft keyboard closing say, ends what Ctrl was for.
  const left = (event: FocusEvent) => {
    const to = event.relatedTarget;
    const toBar = to instanceof Element && to.closest(".key-bar") !== null;
    if (!toBar && bar.target() === target) bar.setCtrl(false);
  };
  element.addEventListener("focusout", left);
  let closed = false;
  void lateFont?.then(() => {
    if (!closed) {
      remeasure(term, family);
      measure();
    }
  });
  return () => {
    closed = true;
    over = true;
    clearTimeout(retry);
    clearInterval(beating);
    document.removeEventListener("visibilitychange", shown);
    detachTakeover();
    element.removeEventListener("pointerdown", aim);
    element.removeEventListener("focusin", aim);
    element.removeEventListener("focusout", left);
    unregister();
    unguard();
    unkeepF6();
    scroll.detach();
    releaseInput();
    observer.disconnect();
    typed.dispose();
    binary.dispose();
    ws?.close();
    term.dispose();
    unhook();
  };
}

/**
 * Measures the cell and draws every glyph again, for a font that arrived after the terminal
 * opened. xterm.js measures only when its family changes, and the WebGL renderer would keep the
 * glyphs it drew in the fallback font, so the family is changed and changed back.
 */
function remeasure(term: Xterm, family: string): void {
  term.options.fontFamily = "monospace";
  term.options.fontFamily = family;
  term.clearTextureAtlas();
}

/**
 * WebGL where it draws correctly, xterm.js's DOM renderer otherwise. Under phone emulation WebGL
 * drew every glyph about twice too large while the DOM renderer was right, so a touch-first
 * device gets the DOM renderer.
 */
function loadRenderer(term: Xterm): void {
  if (matchMedia("(pointer: coarse)").matches) return;
  try {
    const webgl = new WebglAddon();
    webgl.onContextLoss(() => webgl.dispose());
    term.loadAddon(webgl);
  } catch {
    // No WebGL in this browser: the DOM renderer is already drawing.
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
 * For browser tests, per view: the screen as text, the top line in view, whether the view is at
 * the bottom (not scrolled back into the page's own scrollback), whether the program is on its
 * alternate screen, the background it paints, the colours a program wrote text in, whichever
 * renderer draws, the font family it draws in, and its columns and rows.
 */
function exposeForTests(
  terminalId: string,
  term: Xterm,
  alternate: () => boolean,
  gliding: () => boolean,
): () => void {
  const views: Record<string, unknown> = Reflect.get(globalThis, "bazhenViews") ?? {};
  Reflect.set(globalThis, "bazhenViews", views);
  views[terminalId] = {
    screen: () => screenText(term),
    viewportTop: () => term.buffer.active.viewportY,
    atBottom: () => term.buffer.active.viewportY === term.buffer.active.baseY,
    alternate,
    gliding,
    background: () => term.options.theme?.background,
    foregrounds: () => foregrounds(term),
    fontFamily: () => term.options.fontFamily,
    cursor: () => [term.buffer.active.cursorX, term.buffer.active.cursorY],
    grid: () => `${term.cols}x${term.rows}`,
  };
  return () => delete views[terminalId];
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
    const width = line?.length ?? 0;
    for (let x = 0; x < width; x++) {
      const cell = line?.getCell(x);
      if (cell === undefined || cell.getChars().trim() === "") continue;
      if (cell.isFgRGB()) seen.add(`#${cell.getFgColor().toString(16).padStart(6, "0")}`);
      else if (cell.isFgPalette()) seen.add(String(cell.getFgColor()));
      else seen.add("default");
    }
  }
  return [...seen];
}

function screenText(term: Xterm): string {
  const buffer = term.buffer.active;
  const lines: string[] = [];
  for (let y = 0; y < buffer.length; y++) {
    lines.push(buffer.getLine(y)?.translateToString(true) ?? "");
  }
  return lines.join("\n");
}

/** A string of byte values, as xterm.js hands binary input over. */
const latin1 = (data: string) => Uint8Array.from(data, (c) => c.charCodeAt(0));
