import type { Colours } from "@bazhen/protocol/web";
import type { CSSProperties } from "react";
import { Button } from "./Button.tsx";
import { StatusChip } from "./StatusChip.tsx";
import { COLOURS, COLOURS_NAMES, terminalColours } from "./terminal-values.ts";
import { TONES } from "./tone.ts";
import { type TerminalToken, tokenVar } from "./token-sheet.ts";
import { useScheme, type StoryMeta } from "./story-kit.tsx";

export default { title: "Themes" } satisfies StoryMeta;

const stack: CSSProperties = { display: "grid", gap: "var(--space-12)" };
const row: CSSProperties = { display: "flex", flexWrap: "wrap", gap: "var(--space-8)" };
/** What a program writes in: the text, and the sixteen but black, which is a ground in dark. */
const WRITTEN: readonly TerminalToken[] = [...terminalColours("dark").keys()].filter(
  (token) =>
    /-(text|muted)$|-ansi-/.test(token) && !/-(selection|banner)-|-ansi-black$/.test(token),
);

/** A page and a terminal in `colours`: text, what is picked, tones, buttons and the sixteen. */
function Sample({ colours }: { colours: Colours }) {
  const scheme = useScheme();
  return (
    <section
      data-colors={colours}
      aria-label={COLOURS_NAMES[colours]}
      style={{
        ...stack,
        padding: "var(--space-16)",
        background: "var(--color-bg)",
        color: "var(--color-text)",
      }}
    >
      <h3 style={{ margin: 0, font: "var(--typography-heading)" }}>{COLOURS_NAMES[colours]}</h3>
      <div>
        Text, <span style={{ color: "var(--color-text-secondary)" }}>secondary</span>,{" "}
        <span style={{ color: "var(--color-text-muted)" }}>muted</span>
      </div>
      <div
        data-current
        style={{ padding: "var(--space-8)", background: "var(--color-surface-selected)" }}
      >
        A picked row
      </div>
      <div style={row}>
        <Button variant="primary">Primary</Button>
        <Button>Secondary</Button>
        <Button variant="attention">Attention</Button>
        <Button variant="danger">Danger</Button>
      </div>
      <div style={row}>
        {TONES.map((tone) => (
          <StatusChip key={tone} tone={tone} label={tone} />
        ))}
      </div>
      <div style={row}>
        {TONES.map((tone) => (
          <StatusChip key={tone} tone={tone} label={tone} variant="solid" />
        ))}
      </div>
      <div
        data-terminal={scheme}
        style={{
          ...row,
          padding: "var(--space-12)",
          background: tokenVar("color-terminal-bg"),
          font: "var(--typography-code)",
        }}
      >
        {WRITTEN.map((token) => (
          <span key={token} style={{ color: tokenVar(token) }}>
            {token.replace(/^color-terminal-(ansi-)?/, "")}
          </span>
        ))}
      </div>
    </section>
  );
}

/**
 * Every theme but Bazhen's own, in which all other stories are drawn: one page however many there
 * are, so a theme adds no picture.
 */
export const Samples = () => (
  <div style={{ display: "grid", gap: "var(--space-24)" }}>
    {COLOURS.filter((colours) => colours !== "bazhen").map((colours) => (
      <Sample key={colours} colours={colours} />
    ))}
  </div>
);
