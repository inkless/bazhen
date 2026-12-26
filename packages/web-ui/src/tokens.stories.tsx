import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type ComponentType,
  type CSSProperties,
} from "react";
import tokens from "./tokens.generated.css?raw";
import type { StoryMeta } from "./story-kit.tsx";
import { rootDeclarations, sheetTokens, tokenVar, type SheetToken } from "./token-sheet.ts";

export default { title: "Tokens" } satisfies StoryMeta;

/*
 * Every token but the colours (those are "Colour tokens"), one story a category. Each lists its
 * category from the generated stylesheet and draws every token through its custom property, so a
 * changed value, a new token or a removed one changes the screenshot. The values printed are the
 * page's, so a coarse frame prints its coarse sizes and reduced motion its 0ms.
 */

const category = (name: string) => sheetTokens(tokens, name);
const SPACE = category("space");
const RADIUS = category("radius");
const SIZE = category("size").filter((name) => !name.startsWith("size-class-"));
const SIZE_CLASS = category("size-class");
const STROKE = [...category("stroke"), ...category("focus")];
const TYPOGRAPHY = category("typography");
const FONT = category("font");
const ELEVATION = category("elevation");
const Z = category("z");
const MOTION = [...category("duration"), ...category("easing")];
/** Each token's value as the stylesheet's root declares it, whatever the page's preferences. */
const DECLARED = new Map(rootDeclarations(tokens).map((d) => [d.property.slice(2), d.value]));

/**
 * What `read` makes of the computed style of the element it is given, after the commit that drew
 * it: on the index, a coarse pane's tokens reach its root as that commit ends, after its stories'
 * layout effects, so this reads in a passive effect, which runs once the whole commit is done.
 * `read` is a stable function, so it reads once an element.
 */
function useComputed<E extends HTMLElement>(read: (style: CSSStyleDeclaration) => string) {
  const ref = useRef<E>(null);
  const [value, setValue] = useState("");
  useEffect(() => {
    if (ref.current !== null) setValue(read(getComputedStyle(ref.current)));
  }, [read]);
  return [ref, value] as const;
}

/** A token's value as the page computes it. */
function Value({ name }: { name: SheetToken }) {
  const read = useCallback(
    (style: CSSStyleDeclaration) => style.getPropertyValue(`--${name}`).trim(),
    [name],
  );
  const [ref, value] = useComputed<HTMLElement>(read);
  return <code ref={ref}>{value}</code>;
}

const table: CSSProperties = { borderCollapse: "collapse" };
const cell: CSSProperties = { padding: "var(--space-4) var(--space-8)", verticalAlign: "middle" };

type Drawn = ComponentType<{ name: SheetToken }>;

/** A table of a category's tokens: each one's name, what it draws (if it draws), and its value. */
function Tokens({
  label,
  names,
  Draw,
  declared = false,
}: {
  label: string;
  names: readonly SheetToken[];
  Draw?: Drawn;
  declared?: boolean;
}) {
  return (
    <table aria-label={label} style={table}>
      <tbody>
        {names.map((name) => (
          <tr key={name}>
            <td style={cell}>
              <code>--{name}</code>
            </td>
            {Draw === undefined ? null : (
              <td style={cell}>
                <Draw name={name} />
              </td>
            )}
            {declared ? (
              <td style={cell}>
                <code>{DECLARED.get(name)}</code>
              </td>
            ) : null}
            <td style={cell}>
              <Value name={name} />
            </td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

const fill: CSSProperties = { display: "block", background: "var(--color-accent)" };

const Bar: Drawn = ({ name }) => (
  <span style={{ ...fill, width: tokenVar(name), height: "var(--space-8)" }} />
);

const Corner: Drawn = ({ name }) => (
  <span
    style={{
      display: "block",
      width: "var(--size-control)",
      height: "var(--size-control)",
      border: "var(--stroke-hairline) solid var(--color-border-strong)",
      borderRadius: tokenVar(name),
      background: "var(--color-surface-selected)",
    }}
  />
);

const Square: Drawn = ({ name }) => (
  <span style={{ ...fill, width: tokenVar(name), height: tokenVar(name) }} />
);

const stroked: CSSProperties = {
  display: "block",
  width: "var(--space-24)",
  height: "var(--space-16)",
  background: "var(--color-surface-selected)",
};

/** A stroke as the edge round a box; the focus ring's width and offset as the ring. */
const Stroked: Drawn = ({ name }) =>
  name.startsWith("focus-") ? (
    <span
      style={{
        ...stroked,
        outline: "var(--focus-ring-width) solid var(--color-focus-ring)",
        outlineOffset:
          name === "focus-ring-offset-filled"
            ? "var(--focus-ring-offset-filled)"
            : "var(--focus-ring-offset)",
      }}
    />
  ) : (
    <span style={{ ...stroked, boxShadow: `inset 0 0 0 ${tokenVar(name)} var(--color-accent)` }} />
  );

/** Each spacing step, as a bar that long. */
export const Space = () => <Tokens label="space" names={SPACE} Draw={Bar} />;

/** Each corner radius, on a control-sized square. */
export const Radius = () => <Tokens label="radius" names={RADIUS} Draw={Corner} />;

/** Each size, as a square that size: a target, a control, a row, an icon, a lamp, a dot. */
export const Size = () => <Tokens label="size" names={SIZE} Draw={Square} />;

/** The size classes a width query breaks at, as values: a bar that wide doesn't fit a phone. */
export const SizeClass = () => <Tokens label="size classes" names={SIZE_CLASS} />;

/** The strokes, each a bar on a box's start edge, and the focus ring around a box. */
export const Stroke = () => <Tokens label="stroke" names={STROKE} Draw={Stroked} />;

const unligated: CSSProperties = { fontVariantLigatures: "none" };

const metrics = (style: CSSStyleDeclaration) =>
  `${style.fontSize} / ${style.lineHeight}, ${style.letterSpacing}`;

/** A role's size, line height and letter spacing, as the page computes them for a line in it. */
function Metrics({ name, tracking }: { name: SheetToken; tracking: SheetToken | undefined }) {
  const [ref, value] = useComputed<HTMLElement>(metrics);
  return (
    <code
      ref={ref}
      style={{
        ...unligated,
        font: tokenVar(name),
        ...(tracking === undefined ? {} : { letterSpacing: tokenVar(tracking) }),
      }}
    >
      <span
        style={{
          ...unligated,
          font: "var(--typography-code)",
          letterSpacing: "var(--typography-code-letter-spacing)",
        }}
      >
        {value}
      </span>
    </code>
  );
}

/** The roles set in a monospace family, which take a command as their sample. */
const MONO = new Set(
  rootDeclarations(tokens)
    .filter((d) => /\bmonospace\b/.test(d.value))
    .map((d) => d.property.slice(2)),
);

/** Each type role: its name, its size and line height, and a line set in it. */
export const Type = () => {
  const names = TYPOGRAPHY;
  const spacing = (name: SheetToken) => names.find((n) => n === `${name}-letter-spacing`);
  return (
    <table aria-label="type" style={table}>
      <tbody>
        {names
          .filter((name) => !name.endsWith("-letter-spacing"))
          .map((name) => {
            const tracking = spacing(name);
            return (
              <tr key={name}>
                <td style={cell}>
                  <code>--{name}</code>
                </td>
                <td style={cell}>
                  <Metrics name={name} tracking={tracking} />
                </td>
                <td
                  style={{
                    ...cell,
                    font: tokenVar(name),
                    ...(tracking === undefined ? {} : { letterSpacing: tokenVar(tracking) }),
                    ...(MONO.has(name) ? unligated : {}),
                  }}
                >
                  {MONO.has(name) ? "git status -> clean" : "Three agents are waiting on you"}
                </td>
              </tr>
            );
          })}
      </tbody>
    </table>
  );
};

/** A font primitive drawn in its own step: a size, a family or a weight. */
const FontStep: Drawn = ({ name }) => {
  const step: CSSProperties = name.startsWith("font-size-")
    ? { fontSize: tokenVar(name) }
    : name.startsWith("font-family-")
      ? { fontFamily: tokenVar(name) }
      : { fontWeight: tokenVar(name) };
  return <span style={{ ...unligated, ...step }}>Aa 0Il1</span>;
};

/** The font steps the type roles alias: screens use a role, never a step, so these are its parts. */
export const Font = () => <Tokens label="font" names={FONT} Draw={FontStep} />;

/** A card raised as `style` raises it, labelled. */
function Card({ label, style }: { label: string; style: CSSProperties }) {
  return (
    <div
      style={{
        padding: "var(--space-12) var(--space-16)",
        border: "var(--stroke-hairline) solid transparent",
        borderRadius: "var(--radius-m)",
        ...style,
      }}
    >
      {label}
    </div>
  );
}

/** The elevation levels, each a card with its level's surface, border and shadow, and a drawer. */
export const Elevation = () => {
  const names = ELEVATION;
  const levels = names.flatMap((name) => /^elevation-(\d+)-surface$/.exec(name)?.[1] ?? []);
  const named = (suffix: string) => names.find((name) => name === `elevation-${suffix}`);
  const drawers = names.filter((name) => name.startsWith("elevation-drawer-"));
  return (
    <div
      style={{
        display: "flex",
        flexWrap: "wrap",
        gap: "var(--space-24)",
        padding: "var(--space-16)",
      }}
    >
      {levels.map((level) => {
        const [surface, border, shadow] = ["surface", "border", "shadow"].map((part) =>
          named(`${level}-${part}`),
        );
        return (
          <Card
            key={level}
            label={`elevation ${level}`}
            style={{
              ...(surface === undefined ? {} : { background: tokenVar(surface) }),
              ...(border === undefined ? {} : { borderColor: tokenVar(border) }),
              ...(shadow === undefined ? {} : { boxShadow: tokenVar(shadow) }),
            }}
          />
        );
      })}
      {drawers.map((name) => (
        <Card
          key={name}
          label={name.replace("elevation-", "")}
          style={{ background: "var(--elevation-0-surface)", boxShadow: tokenVar(name) }}
        />
      ))}
    </div>
  );
};

/**
 * The stacking order: a card a layer, each placed by its own z-index and written in the reverse
 * order, so the picture shows the order the tokens give.
 */
export const Stacking = () => {
  const names = Z;
  return (
    <div
      role="list"
      aria-label="stacking order"
      style={{
        position: "relative",
        isolation: "isolate",
        height: `calc(${String(names.length)} * var(--space-24) + var(--size-row))`,
      }}
    >
      {names.toReversed().map((name) => {
        const at = names.indexOf(name);
        return (
          <div
            key={name}
            role="listitem"
            style={{
              position: "absolute",
              insetBlockStart: `calc(${String(at)} * var(--space-24))`,
              insetInlineStart: `calc(${String(at)} * var(--space-16))`,
              zIndex: tokenVar(name),
              width: "min(16rem, 70%)",
              height: "var(--size-row)",
              padding: "var(--space-2) var(--space-8)",
              boxSizing: "border-box",
              border: "var(--stroke-hairline) solid var(--elevation-2-border)",
              borderRadius: "var(--radius-s)",
              background: "var(--elevation-2-surface)",
            }}
          >
            <code>--{name}</code> <Value name={name} />
          </div>
        );
      })}
    </div>
  );
};

/**
 * The durations and easings, as their values, since a screenshot can't show motion: as the root
 * declares each, then as the page computes it, which reduced motion, as the gallery is drawn,
 * makes 0ms.
 */
export const Motion = () => <Tokens label="motion" names={MOTION} declared />;
