import type { Colours, TuiTheme } from "@bazhen/protocol/web";
import { useSyncExternalStore } from "react";
import { Radio, RadioGroup } from "react-aria-components";
import { COLOURS, COLOURS_NAMES, isColours, terminalColours } from "./terminal-values.ts";
import type { TerminalToken } from "./token-sheet.ts";
import type { ThemeStore } from "./theme.ts";

const SIDES: readonly TuiTheme[] = ["light", "dark"];
const DOTS: readonly TerminalToken[] = [
  "color-terminal-ansi-red",
  "color-terminal-ansi-yellow",
  "color-terminal-ansi-green",
  "color-terminal-ansi-blue",
];

/** One side of a theme: its ground, its text and a few of its colours, whatever the page's own. */
function Side({ colours, side }: { readonly colours: Colours; readonly side: TuiTheme }) {
  const drawn = terminalColours(side, colours);
  const hex = (name: TerminalToken) => drawn.get(name)?.hex;
  return (
    <span
      className="colours-side"
      style={{ background: hex("color-terminal-bg"), color: hex("color-terminal-text") }}
    >
      Aa
      <span className="colours-dots">
        {DOTS.map((dot) => (
          <span key={dot} className="colours-dot" style={{ background: hex(dot) }} />
        ))}
      </span>
    </span>
  );
}

/**
 * Whose colours a theme store's page is drawn in: a tile for each theme, its light side beside its
 * dark one. `describedBy` is the id of what it says of itself.
 */
export function ColoursSwitch({
  store,
  describedBy,
}: {
  readonly store: ThemeStore;
  readonly describedBy?: string;
}) {
  const selected = useSyncExternalStore(store.subscribe, store.colours);
  return (
    <RadioGroup
      aria-label="Colors"
      {...(describedBy === undefined ? {} : { "aria-describedby": describedBy })}
      className="colours-switch"
      orientation="horizontal"
      value={selected}
      onChange={(value) => {
        if (isColours(value)) store.chooseColours(value);
      }}
    >
      {COLOURS.map((colours) => (
        <Radio key={colours} value={colours} className="colours-tile">
          <span className="colours-sides" aria-hidden="true">
            {SIDES.map((side) => (
              <Side key={side} colours={colours} side={side} />
            ))}
          </span>
          {COLOURS_NAMES[colours]}
        </Radio>
      ))}
    </RadioGroup>
  );
}
