import type { CSSProperties } from "react";
import { tokenVar, type Scheme, type TerminalToken, type ThemeToken } from "./token-sheet.ts";
import { terminalColours, type Resolved } from "./terminal-values.ts";
import { themeColours } from "./token-values.ts";
import generated from "./tokens.generated.primitives.json" with { type: "json" };
import { useScheme, type StoryMeta } from "./story-kit.tsx";

export default { title: "Colour tokens" } satisfies StoryMeta;

type Steps = Readonly<Record<Scheme, Readonly<Record<string, string>>>>;
const THEME_STEPS: Steps = generated.theme;
const TERMINAL_STEPS: Steps = generated.terminal;

const swatch: CSSProperties = {
  display: "inline-block",
  boxSizing: "border-box",
  width: "var(--space-20)",
  height: "var(--space-20)",
  verticalAlign: "middle",
  border: "var(--stroke-hairline) solid var(--color-border-strong)",
};

/** A table of semantic colours: each one's swatch, its name, the primitive it is, and its hex. */
function Colours({
  label,
  colours,
  steps,
}: {
  label: string;
  colours: ReadonlyMap<ThemeToken | TerminalToken, Resolved>;
  steps: Readonly<Record<string, string>>;
}) {
  return (
    <table aria-label={label}>
      <tbody>
        {[...colours].map(([name, colour]) => (
          <tr key={name}>
            <td>
              <span style={{ ...swatch, background: tokenVar(name) }} />
            </td>
            <td>
              <code>--{name}</code>
            </td>
            <td style={{ whiteSpace: "nowrap", paddingInlineEnd: "var(--space-8)" }}>
              {steps[name] === undefined ? "own value" : <code>{steps[name]}</code>}
            </td>
            <td>
              <code>{colour.hex}</code>
            </td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

/**
 * Every semantic colour, from design/tokens/, with the primitive it comes from (its own value when
 * it aliases none) and the hex it resolves to in the story's scheme, then the terminal's in the set
 * of that scheme. A system preference for more contrast draws its overrides.
 */
export const Semantic = () => {
  const scheme = useScheme();
  return (
    <div>
      <Colours
        label={`${scheme} colours`}
        colours={themeColours(scheme, false)}
        steps={THEME_STEPS[scheme]}
      />
      <div data-terminal={scheme} style={{ marginBlockStart: "var(--space-24)" }}>
        <Colours
          label={`${scheme} terminal colours`}
          colours={terminalColours(scheme)}
          steps={TERMINAL_STEPS[scheme]}
        />
      </div>
    </div>
  );
};

const PRIMITIVES = new Map(Object.entries(generated.colours));
const STEP = /^(.+)\.(\d+)$/;
/** The scales, by name and in the source's order: what has numbered steps. */
const SCALES = [...new Set([...PRIMITIVES.keys()].flatMap((name) => STEP.exec(name)?.[1] ?? []))];
const STEPS = Array.from({ length: 12 }, (_, i) => String(i + 1));
const DARK = SCALES.filter((scale) => scale.endsWith("-dark"));
const isPaired = (scale: string) => DARK.includes(`${scale}-dark`);
/** The scales with a -dark one first, so each is on its row, then those with none. */
const LIGHT = [
  ...SCALES.filter(isPaired),
  ...SCALES.filter((scale) => !isPaired(scale) && !DARK.includes(scale)),
];

/** A primitive's swatch, its name and value in its label and tooltip; nothing for a step not there. */
function Primitive({ name }: { name: string }) {
  const colour = PRIMITIVES.get(name);
  if (colour === undefined) return null;
  const label = `${name}: ${colour.hex}, ${colour.css}`;
  return (
    <span
      role="img"
      aria-label={label}
      title={label}
      style={{ ...swatch, background: colour.css }}
    />
  );
}

const packed: CSSProperties = { padding: 0, lineHeight: 0 };

/** Scales as rows of their 12 steps. */
function Scales({ label, names }: { label: string; names: readonly string[] }) {
  return (
    <table aria-label={label} style={{ borderCollapse: "collapse" }}>
      <thead>
        <tr>
          <td />
          {STEPS.map((step) => (
            <th key={step} scope="col" style={{ padding: 0, font: "var(--typography-caption)" }}>
              {step}
            </th>
          ))}
        </tr>
      </thead>
      <tbody>
        {names.map((scale) => (
          <tr key={scale}>
            <th
              scope="row"
              style={{ padding: 0, paddingInlineEnd: "var(--space-8)", textAlign: "start" }}
            >
              <code>{scale}</code>
            </th>
            {STEPS.map((step) => (
              <td key={step} style={packed}>
                <Primitive name={`${scale}.${step}`} />
              </td>
            ))}
          </tr>
        ))}
      </tbody>
    </table>
  );
}

const row: CSSProperties = { display: "flex", flexWrap: "wrap", gap: "var(--space-16)" };

/**
 * Every primitive, whatever the scheme: each scale's 12 steps, light beside -dark, then those that
 * are no step of a scale. To look at only: a screen draws a semantic colour.
 */
export const Primitives = () => (
  <div style={{ display: "grid", gap: "var(--space-24)" }}>
    <div style={{ ...row, alignItems: "start" }}>
      <Scales label="light scales" names={LIGHT} />
      <Scales label="dark scales" names={DARK} />
    </div>
    <div style={row}>
      {[...PRIMITIVES.keys()]
        .filter((name) => !STEP.test(name))
        .map((name) => (
          <span key={name}>
            <Primitive name={name} /> <code>{name}</code>
          </span>
        ))}
    </div>
  </div>
);
