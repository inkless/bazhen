import type { TuiTheme } from "@bazhen/protocol/web";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { LiveStatus } from "@bazhen/web-ui/LiveStatus.tsx";
import { terminalFont } from "@bazhen/web-ui/font.ts";
import { isApple } from "@bazhen/web-ui/keys.ts";
import { type ReactNode, useEffect, useRef, useState } from "react";
import type { GridSize, StreamStatus } from "../client/terminal-stream.ts";
import { FOLLOWING, type Follow } from "./follow.ts";
import { APPLE_KEY_MAP, DEFAULT_KEY_MAP } from "./keymap.ts";
import { type Session, openSession } from "./session.ts";
import { useStreams } from "./streams.ts";
import type { TerminalKind } from "./wheel.ts";
import { drivenWords, followWords, liveWords, wellWords } from "./words.ts";
import "./terminal.css";

export interface TerminalProps {
  readonly terminalId: string;
  /** The terminal's generation: a program started again in it gets a new view. */
  readonly generation: number;
  readonly kind: TerminalKind;
  /** The terminal set its program was started for, which it is drawn in whatever the page's. */
  readonly theme: TuiTheme;
  /** What a screen reader calls it. */
  readonly label: string;
  /** Draws the head above the well, placing who drives when that is another view. */
  readonly head?: (driven: ReactNode) => ReactNode;
}

interface View {
  readonly status: StreamStatus;
  readonly grid: GridSize | null;
  readonly notice: string | null;
  readonly follow: Follow;
}

const OPENING: View = {
  status: { kind: "connecting" },
  grid: null,
  notice: null,
  follow: FOLLOWING,
};

/** A terminal's live screen, which fills its parent. Typing in it takes it over; looking doesn't. */
export const Terminal = (props: TerminalProps) => (
  <TerminalView
    key={`${props.terminalId}:${props.generation}:${props.kind}:${props.theme}`}
    {...props}
  />
);

function TerminalView({ terminalId, kind, theme, label, head }: TerminalProps) {
  const env = useStreams();
  const host = useRef<HTMLDivElement>(null);
  const session = useRef<Session>(null);
  const [view, setView] = useState(OPENING);

  useEffect(() => {
    const element = host.current;
    if (element === null) return undefined;
    let live = true;
    const change = (next: Partial<View>) => setView((now) => ({ ...now, ...next }));
    const font = terminalFont();
    void font.ready.then((inTime) => {
      if (!live) return;
      const keyMap = isApple(navigator.userAgent) ? APPLE_KEY_MAP : DEFAULT_KEY_MAP;
      const lateFont = inTime ? null : font.settled;
      session.current = openSession(
        element,
        env,
        { terminalId, kind, theme, keyMap, lateFont },
        {
          status: (status) =>
            change(status.kind === "attached" ? { status } : { status, notice: null }),
          geometry: (grid) => change({ grid }),
          notice: (notice) => change({ notice }),
          follow: (follow) => change({ follow }),
        },
      );
    });
    return () => {
      live = false;
      session.current?.close();
      session.current = null;
    };
  }, [env, terminalId, kind, theme]);

  const { status, grid, notice, follow } = view;
  const driven = drivenWords(status, grid);
  const words = wellWords(status);
  const place = followWords(status, follow);
  return (
    <section aria-label={label} className="terminal" data-terminal={theme}>
      {head?.(driven)}
      <LiveStatus text={words ?? driven ?? ""} />
      <div
        className="terminal-well"
        aria-busy={status.kind === "connecting"}
        data-away={status.kind === "reconnecting" || undefined}
      >
        <div ref={host} className="terminal-host" />
        {words !== null && (
          <p aria-hidden className="terminal-words">
            {words}
          </p>
        )}
        {notice !== null && (
          <p role="status" className="terminal-words terminal-notice">
            {notice}
          </p>
        )}
        {!follow.following && (
          <div className="terminal-live">
            <Button
              variant="primary"
              // A press leaves focus, and a phone's keyboard, where it was. A key's press had it
              // here, on a button about to go.
              preventFocusOnPress
              onPress={({ pointerType }) => {
                session.current?.toLive();
                if (pointerType === "keyboard" || pointerType === "virtual") {
                  session.current?.focus();
                }
              }}
            >
              {liveWords(follow)}
            </Button>
          </div>
        )}
      </div>
      <div className="terminal-status" data-following={follow.following}>
        {place !== null && <p>{place}</p>}
      </div>
    </section>
  );
}
