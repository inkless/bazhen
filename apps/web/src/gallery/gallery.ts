import type { ComponentType } from "react";
import { cssDeclarations, type Scheme, type SheetToken } from "../ui/token-sheet.ts";

/**
 * A story file's default export, in the Component Story Format's shape. `component` is the
 * component the file covers; it is left out only by a story of no component, such as the colour
 * tokens.
 */
export interface StoryMeta {
  readonly title: string;
  readonly component?: ComponentType<never>;
}

export interface Story {
  /** Storybook's: the title and the export's name, each in kebab case, joined by `--`. */
  readonly id: string;
  readonly title: string;
  readonly name: string;
  readonly file: string;
  readonly render: ComponentType;
}

export type Input = "fine" | "coarse";

export type View =
  | { readonly kind: "index"; readonly story: string | undefined; readonly input: Input }
  | {
      readonly kind: "frame";
      readonly story: string;
      readonly scheme: Scheme;
      readonly input: Input;
    }
  | { readonly kind: "refused"; readonly reason: string };

const words = (name: string) =>
  name
    .replace(/([a-z0-9])([A-Z])/g, "$1 $2")
    .split(/[^A-Za-z0-9]+/)
    .filter((w) => w !== "");

const kebab = (name: string) =>
  words(name)
    .map((w) => w.toLowerCase())
    .join("-");

/** `WithIcon` reads as "With icon". */
const sentence = (name: string) => {
  const text = words(name).join(" ").toLowerCase();
  return text.charAt(0).toUpperCase() + text.slice(1);
};

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null;

const isComponent = (value: unknown): value is ComponentType => typeof value === "function";

/**
 * Every story in the story files `import.meta.glob` gathered, keyed by path: each named export,
 * in name order, since a module's exports carry no order of their own. A named export that isn't
 * a component is refused rather than dropped, so a story the gallery can't draw never counts as
 * one: CSF's object stories (`{ args }`, `{ render }`) aren't read.
 */
export function storyIndex(modules: Readonly<Record<string, unknown>>): Story[] {
  const byId = new Map<string, Story>();
  for (const [file, module] of Object.entries(modules)) {
    const meta = isRecord(module) ? module["default"] : undefined;
    const title = isRecord(meta) ? meta["title"] : undefined;
    if (!isRecord(module) || typeof title !== "string" || title === "") {
      throw new Error(`${file}: its default export needs a title`);
    }
    for (const [name, render] of Object.entries(module)) {
      if (name === "default") continue;
      if (!isComponent(render)) {
        throw new Error(`${file}: ${name} is no story; a story is a component that takes no props`);
      }
      const id = `${kebab(title)}--${kebab(name)}`;
      const taken = byId.get(id);
      if (taken !== undefined) {
        throw new Error(`${file} and ${taken.file} both have the story ${id}`);
      }
      byId.set(id, { id, title, name: sentence(name), file, render });
    }
  }
  return [...byId.values()].toSorted(
    (a, b) => a.title.localeCompare(b.title) || a.id.localeCompare(b.id),
  );
}

const INPUTS: readonly Input[] = ["fine", "coarse"];
const SCHEMES: readonly Scheme[] = ["light", "dark"];

/** What the gallery's query string asks for. */
export function parseView(search: string): View {
  const query = new URLSearchParams(search);
  const inputParam = query.get("input") ?? "fine";
  const input = INPUTS.find((i) => i === inputParam);
  if (input === undefined) {
    return { kind: "refused", reason: `input is fine or coarse, not "${inputParam}"` };
  }
  const frame = query.get("frame");
  if (frame === null) return { kind: "index", story: query.get("story") ?? undefined, input };
  const schemeParam = query.get("scheme") ?? "";
  const scheme = SCHEMES.find((s) => s === schemeParam);
  if (scheme === undefined) {
    return {
      kind: "refused",
      reason: `a frame needs scheme=light or scheme=dark, not "${schemeParam}"`,
    };
  }
  return { kind: "frame", story: frame, scheme, input };
}

/** The query string of the index on a story. */
export function indexUrl(story: string, input: Input): string {
  const query = new URLSearchParams({ story });
  if (input === "coarse") query.set("input", input);
  return `?${query.toString()}`;
}

/** The query string of one story's frame. */
export function frameUrl(story: string, scheme: Scheme, input: Input): string {
  const query = new URLSearchParams({ frame: story, scheme });
  if (input === "coarse") query.set("input", input);
  return `?${query.toString()}`;
}

const COARSE = "@media (pointer: coarse)";

/**
 * The tokens a stylesheet sets for a coarse pointer, as `[property, value]`: what a frame sets on
 * its root to draw coarse input under a mouse, which no media query can be told to match.
 */
export const coarseDeclarations = (css: string): [string, string][] =>
  cssDeclarations(css)
    .filter((d) => d.within[0] === COARSE && d.property.startsWith("--"))
    .map((d) => [d.property, d.value]);

/** The declarations a stylesheet makes at its root itself: in no media query, theme or rule. */
export const rootDeclarations = (css: string) =>
  cssDeclarations(css).filter((d) => d.within.length === 1 && d.within[0] === ":root");

/** Whether a custom property's name, past its `--`, has a token's shape: `space-2`, `z-toast`. */
const isTokenName = (name: string): name is SheetToken =>
  /^[a-z][a-z0-9]*(-[a-z0-9]+)*$/.test(name);

/**
 * The tokens of a category (`space` for `--space-2`, `--space-4` …) as a stylesheet declares them
 * at its root, once each and in order: what a story that draws every token of a category reads,
 * so its list can't drift from design/tokens/.
 */
export const sheetTokens = (css: string, category: string): SheetToken[] => [
  ...new Set(
    rootDeclarations(css)
      .map((d) => d.property.slice(2))
      .filter((name) => name.startsWith(`${category}-`))
      .filter(isTokenName),
  ),
];
