import { useEffect, useRef, useState } from "react";
import { Terminal as Xterm } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import type { TuiTheme } from "@bazhen/protocol/web";
import { contrast, tokenVar } from "@bazhen/web-ui/token-sheet.ts";
import { terminalColours, type Resolved } from "@bazhen/web-ui/token-values.ts";
import { terminalFont, terminalFontFamily } from "@bazhen/web-ui/font.ts";
import { terminalTheme } from "./theme.ts";
import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";

export default { title: "Terminal palette" } satisfies StoryMeta;

const ANSI_TOKEN = "color-terminal-ansi-";
const ESC = "\u001b";
const sgr = (codes: string, text: string) => `${ESC}[${codes}m${text}${ESC}[0m`;

/**
 * The set's eight ANSI colours by name, in SGR order (30–37), as normal, bold and bright text,
 * one row each. In dark, black is shown as programs use it, a cell painted with it (40) and
 * ansi-white written on it, since there it is the background's own end of the scale.
 */
function sample(set: TuiTheme): string {
  const names = [...terminalColours(set).keys()]
    .filter((token) => token.startsWith(ANSI_TOKEN) && !token.startsWith(`${ANSI_TOKEN}bright-`))
    .map((token) => token.slice(ANSI_TOKEN.length));
  // SGR's colour 0 is the set's first, ansi-black.
  const painted = (i: number) => set === "dark" && i === 0;
  return [
    names.map((name, i) => sgr(painted(i) ? "37;40" : `3${String(i)}`, name)).join(" "),
    names.map((name, i) => sgr(painted(i) ? "1;37;40" : `1;3${String(i)}`, name)).join(" "),
    names.map((name, i) => sgr(`9${String(i)}`, name)).join(" "),
    "the default text, and the cursor after it: ",
  ].join("\r\n");
}

/** What each colour is drawn on: selected text on the selection, everything else on the well. */
const drawnOn = (name: string) =>
  name === "color-terminal-selection-text" ? "color-terminal-selection" : "color-terminal-bg";

function Swatches({ set }: { set: TuiTheme }) {
  const colours = terminalColours(set);
  return (
    <table aria-label={`${set} terminal colours`}>
      <tbody>
        {[...colours].map(([name, colour]) => {
          const on: ReadonlyMap<string, Resolved> = colours;
          const under = on.get(drawnOn(name));
          return (
            <tr key={name}>
              <td>
                <span
                  style={{
                    display: "inline-block",
                    width: "var(--space-24)",
                    height: "var(--space-16)",
                    border: "var(--stroke-hairline) solid var(--color-terminal-text)",
                    background: tokenVar(name),
                  }}
                />
              </td>
              <td>
                <code>--{name}</code>
              </td>
              <td>
                <code>{colour.hex}</code>
              </td>
              <td>
                {under === undefined || name === "color-terminal-bg"
                  ? ""
                  : `${contrast(colour, under).toFixed(2)}:1 on --${drawnOn(name)}`}
              </td>
            </tr>
          );
        })}
      </tbody>
    </table>
  );
}

/**
 * A live xterm.js well in the set, writing its `sample`. It opens once its faces have settled, as
 * the app's terminal would given time, since xterm measures its cell from the font as it opens;
 * until then it is busy.
 */
function Well({ set }: { set: TuiTheme }) {
  const host = useRef<HTMLDivElement>(null);
  const [settled, setSettled] = useState(false);
  useEffect(() => {
    let live = true;
    void terminalFont().settled.then(() => {
      if (live) setSettled(true);
    });
    return () => {
      live = false;
    };
  }, []);
  useEffect(() => {
    const element = host.current;
    if (element === null || !settled) return undefined;
    const term = new Xterm({
      theme: terminalTheme(set),
      fontFamily: terminalFontFamily(null),
      drawBoldTextInBrightColors: false,
      disableStdin: true,
      cols: 64,
      rows: 5,
    });
    term.open(element);
    term.write(sample(set));
    return () => {
      term.dispose();
    };
  }, [set, settled]);
  return (
    <div
      ref={host}
      aria-busy={!settled}
      aria-label={`${set} terminal sample`}
      role="group"
      // Its 64 columns scroll within the well on a narrow screen, on the well's own background.
      style={{ overflowX: "auto", maxWidth: "100%" }}
    />
  );
}

/**
 * One terminal set, drawn inside its own `data-terminal` scope on its own background: the same in
 * both page panes, since the page's scheme must not reach a terminal.
 */
function TerminalSet({ set }: { set: TuiTheme }) {
  return (
    <div
      data-terminal={set}
      style={{
        display: "flex",
        flexDirection: "column",
        gap: "var(--space-12)",
        padding: "var(--space-12)",
        background: "var(--color-terminal-bg)",
        color: "var(--color-terminal-text)",
      }}
    >
      <Well set={set} />
      <Swatches set={set} />
    </div>
  );
}

export const Dark = () => <TerminalSet set="dark" />;

export const Light = () => <TerminalSet set="light" />;
