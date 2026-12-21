import type { ComponentType } from "react";
import type { ThemeStorage } from "@bazhen/web-ui/theme.ts";
import { cssDeclarations, type Scheme } from "@bazhen/web-ui/token-sheet.ts";

export interface Story {
  /** Storybook's: the title and the export's name, each in kebab case, joined by `--`. */
  readonly id: string;
  readonly title: string;
  readonly name: string;
  readonly file: string;
  readonly render: ComponentType;
  /** Its file says it draws an overlay open (`StoryMeta.overlay`). */
  readonly overlay: boolean;
}

/** The stories of one title: what the index shows at a time. */
export interface Group {
  /** The title in kebab case: the hash that opens it. */
  readonly id: string;
  readonly title: string;
  readonly stories: readonly Story[];
}

export type Input = "fine" | "coarse";

export type View =
  | { readonly kind: "index"; readonly input: Input }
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
    const overlay = isRecord(meta) && meta["overlay"] === true;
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
      byId.set(id, { id, title, name: sentence(name), file, render, overlay });
    }
  }
  return [...byId.values()].toSorted(
    (a, b) => a.title.localeCompare(b.title) || a.id.localeCompare(b.id),
  );
}

/** The stories by title, in the order given. */
export function groupsOf(stories: readonly Story[]): Group[] {
  const groups = new Map<string, Group>();
  for (const story of stories) {
    const id = kebab(story.title);
    const { title, stories: before } = groups.get(id) ?? { title: story.title, stories: [] };
    groups.set(id, { id, title, stories: [...before, story] });
  }
  return [...groups.values()];
}

/** The groups' stories whose title and name together hold every word of `query`, case aside. */
export function filterGroups(groups: readonly Group[], query: string): Group[] {
  const wanted = query.toLowerCase().split(/\s+/);
  return groups
    .map((group) => ({
      ...group,
      stories: group.stories.filter((story) => {
        const text = `${story.title} ${story.name}`.toLowerCase();
        return wanted.every((word) => text.includes(word));
      }),
    }))
    .filter((group) => group.stories.length > 0);
}

/** What a hash opens: a group, at one of its stories where it names one. */
export interface Chosen {
  readonly group: Group;
  readonly story: Story | undefined;
}

/** What `hash` opens: `#button`, `#button--variants`, or the first group where it is empty. */
export function chosenBy(hash: string, groups: readonly Group[]): Chosen | undefined {
  const id = hash.replace(/^#/, "");
  for (const group of groups) {
    const story = group.stories.find((s) => s.id === id);
    if (id === "" || id === group.id || story !== undefined) return { group, story };
  }
  return undefined;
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
  if (frame === null) return { kind: "index", input };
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

/** `search` with `name` set to `value`, or without it for `null`. */
function withParam(search: string, name: string, value: string | null): string {
  const query = new URLSearchParams(search);
  if (value === null) query.delete(name);
  else query.set(name, value);
  const text = query.toString();
  return text === "" ? "" : `?${text}`;
}

/** The index's query string `search`, asking for `input`. */
export const withInput = (search: string, input: Input) =>
  withParam(search, "input", input === "coarse" ? input : null);

/** The page's query string, read and replaced in place. */
export interface PageQuery {
  read(): string;
  replace(search: string): void;
}

/** Keeps a theme store's choice in the page's query as `theme`, so a link carries it. */
export const themeInQuery = (query: PageQuery): ThemeStorage => ({
  read: () => new URLSearchParams(query.read()).get("theme"),
  write: (_key, theme) => query.replace(withParam(query.read(), "theme", theme)),
});

/** The query string of one story's frame. */
export function frameUrl(story: string, scheme: Scheme, input: Input): string {
  const query = new URLSearchParams({ frame: story, scheme });
  if (input === "coarse") query.set("input", input);
  return `?${query.toString()}`;
}

const COARSE = "@media (pointer: coarse)";

/**
 * The tokens a stylesheet sets for a coarse pointer, as `[property, value]`: what `applyInput`
 * sets on the page's root to draw coarse input under a mouse, which no media query can be told to match.
 */
export const coarseDeclarations = (css: string): [string, string][] =>
  cssDeclarations(css)
    .filter((d) => d.within[0] === COARSE && d.property.startsWith("--"))
    .map((d) => [d.property, d.value]);

/** Sets the coarse input's tokens on the page's root under coarse input, and clears them under fine. */
export function applyInput(
  input: Input,
  coarse: readonly (readonly [string, string])[],
  style: Pick<CSSStyleDeclaration, "setProperty" | "removeProperty">,
): void {
  for (const [property, value] of coarse) {
    if (input === "coarse") style.setProperty(property, value);
    else style.removeProperty(property);
  }
}
