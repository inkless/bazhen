import type { TuiTheme } from "@bazhen/protocol/web";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { LiveStatus } from "@bazhen/web-ui/LiveStatus.tsx";
import {
  type ReactNode,
  use,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import type { BufferText } from "./buffer-text.ts";
import { KeyBar, useWantsKeyBar } from "./KeyBar.tsx";
import { LinkNotice } from "./LinkNotice.tsx";
import { TerminalText } from "./TerminalText.tsx";
import { UncopiedNotice } from "./UncopiedNotice.tsx";
import {
  ColoursContext,
  CopyContext,
  GuardsCloseContext,
  KeyMapContext,
  LeadsContext,
  SettingsContext,
  useStreams,
} from "./streams.ts";
import { OPENING, type TerminalView, showTerminal } from "./view.ts";
import type { TerminalKind } from "./wheel.ts";
import { useWellWords } from "./use-well-words.ts";
import { drivenWords, followWords, gridWords, liveWords } from "./words.ts";
import "./terminal.css";

export interface TerminalProps {
  readonly terminalId: string;
  /** The terminal's generation: a program started again in it gets a new view. */
  readonly generation: number;
  readonly kind: TerminalKind;
  /** The terminal set its program was started for, which it is drawn in whatever the page's. */
  readonly theme: TuiTheme;
  /**
   * Whether what is typed before it is attached waits for that: only where it can answer nothing
   * the person hasn't seen, as in a shell that runs.
   */
  readonly keepsTyped?: boolean;
  /** What a screen reader calls it. */
  readonly label: string;
  /** Draws the head above the well, placing who drives when that is another view. */
  readonly head?: (driven: ReactNode) => ReactNode;
}

/**
 * A terminal's live screen, which fills its parent. Focus put in it, a click or a key takes it over;
 * looking doesn't.
 */
export const Terminal = (props: TerminalProps) => (
  <Shown key={`${props.terminalId}:${props.generation}`} {...props} />
);

function Shown({
  terminalId,
  generation,
  kind,
  theme,
  keepsTyped = false,
  label,
  head,
}: TerminalProps) {
  const env = useStreams();
  const guardsClose = use(GuardsCloseContext);
  const settings = use(SettingsContext);
  const colours = use(ColoursContext);
  const keyMap = use(KeyMapContext);
  const copy = use(CopyContext);
  const leadOf = use(LeadsContext);
  const well = useRef<HTMLDivElement>(null);
  const view = useRef<TerminalView>(null);
  const copyButton = useRef<HTMLButtonElement>(null);
  const hasBar = useWantsKeyBar();
  // Kept once the sheet closes, as it slides off with its text still in it.
  const [taken, setTaken] = useState<BufferText | null>(null);
  const [isTextOpen, setTextOpen] = useState(false);
  const showText = useCallback((text: BufferText) => {
    // As a press of the bar's button has it: given back to the terminal as the sheet closes, focus
    // could open the keyboard. While the keyboard is up that button isn't there, and focus stays.
    copyButton.current?.focus({ preventScroll: true });
    setTaken(text);
    setTextOpen(true);
  }, []);
  const look = useRef({
    kind,
    theme,
    keepsTyped,
    colours,
    keyMap,
    settings,
    hasLongPress: hasBar,
    copy,
    leadOf,
    showText,
  });
  const [state, setState] = useState(OPENING);

  // In place: opening the stream again would give up the lease and lose the scrollback.
  useEffect(() => {
    look.current = {
      kind,
      theme,
      keepsTyped,
      colours,
      keyMap,
      settings,
      hasLongPress: hasBar,
      copy,
      leadOf,
      showText,
    };
    view.current?.look(look.current);
  }, [kind, theme, keepsTyped, colours, keyMap, settings, hasBar, copy, leadOf, showText]);

  // Before the page is painted, so a terminal shown again is there from the first frame.
  useLayoutEffect(() => {
    if (well.current === null) return undefined;
    const now = showTerminal(env, well.current, {
      terminalId,
      generation,
      look: look.current,
      guardsClose,
    });
    view.current = now;
    const read = () => setState(now.state());
    read();
    const stop = now.subscribe(read);
    return () => {
      stop();
      view.current = null;
      now.hide();
    };
  }, [env, terminalId, generation, guardsClose]);

  const { status, grid, notice, follow, sight, ctrl, uncopied, link } = state;
  const driven = drivenWords(status, grid);
  // Without the grid, whose every change would be read out again.
  const driver = drivenWords(status, null);
  const words = useWellWords(status);
  const place = followWords(status, follow);
  const size = gridWords(status, grid, sight);
  return (
    <section aria-label={label} className="terminal" data-terminal={theme}>
      {head?.(driven)}
      <LiveStatus text={words ?? driver ?? ""} />
      <div
        ref={well}
        className="terminal-well"
        aria-busy={status.kind === "connecting"}
        data-away={status.kind === "reconnecting" || undefined}
        data-watching={(status.kind === "attached" && !status.driving) || undefined}
      >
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
        {uncopied !== null && words === null && (
          <UncopiedNotice
            uncopied={uncopied}
            onCopy={() => view.current?.session()?.copyAgain()}
            toTerminal={() => view.current?.session()?.focus()}
          />
        )}
        {link !== null && words === null && (
          <LinkNotice link={link} onOpen={() => view.current?.session()?.openLink()} />
        )}
        {!follow.following && (
          <div className="terminal-live">
            <Button
              variant="primary"
              // A press leaves focus, and a phone's keyboard, where it was. A key's press had it
              // here, on a button about to go.
              preventFocusOnPress
              onPress={({ pointerType }) => {
                view.current?.session()?.toLive();
                if (pointerType === "keyboard" || pointerType === "virtual") {
                  view.current?.session()?.focus();
                }
              }}
            >
              {liveWords(follow)}
            </Button>
          </div>
        )}
      </div>
      <div
        className="terminal-status"
        data-following={follow.following}
        data-cursor-high={sight.high || undefined}
      >
        {place !== null && <p>{place}</p>}
        <span
          className="terminal-size"
          data-driving={(status.kind === "attached" && status.driving) || undefined}
        >
          {sight.byHand && (
            <Button preventFocusOnPress onPress={() => view.current?.session()?.followCursor()}>
              Follow the cursor
            </Button>
          )}
          {driver !== null && <span className="terminal-size-driven">{driver}</span>}
          {size !== null && <span>{size}</span>}
        </span>
      </div>
      {hasBar && (
        <KeyBar
          copyButton={copyButton}
          ctrl={ctrl}
          onPress={(key) => view.current?.session()?.press(key)}
          onCtrl={(on) => {
            view.current?.session()?.holdCtrl(on);
            // The letter to send with it is typed on the soft keyboard, which focus opens.
            if (on) view.current?.session()?.focus();
          }}
          onCopyText={() => {
            const session = view.current?.session();
            if (session) showText(session.text());
          }}
        />
      )}
      {taken !== null && (
        <TerminalText taken={taken} isOpen={isTextOpen} onOpenChange={setTextOpen} />
      )}
    </section>
  );
}
