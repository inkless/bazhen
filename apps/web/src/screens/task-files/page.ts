import { Lexer, type Token, type Tokens, walkTokens } from "marked";

/** A heading of a page, for its outline: its words, its level from 1, and what a link to it says. */
export interface Heading {
  readonly text: string;
  readonly depth: number;
  readonly slug: string;
}

/** A page of Markdown read into its parts, none of them HTML to be drawn as such. */
export interface Page {
  readonly blocks: readonly Token[];
  /** Each heading that stands on its own, by its token. */
  readonly headings: ReadonlyMap<Token, Heading>;
  /** What a link to each of them says. */
  readonly slugs: ReadonlySet<string>;
  /** Which of its charts each block of mermaid's text is, from 1. */
  readonly charts: ReadonlyMap<Token, number>;
}

/** The most Markdown that is drawn, in characters: a longer page would hold the app up. */
export const MOST_DRAWN = 256 * 1024;

/** The most cells its tables may come to: each row is filled up to its table's width. */
export const MOST_CELLS = 50_000;

/** The most cells the tables of `text` can come to: a table ends at an empty line at the latest. */
function cellsIn(text: string): number {
  let cells = 0;
  let rows = 0;
  let width = 0;
  for (const line of [...text.split(/\r\n|\r|\n/), ""]) {
    if (/^ *$/.test(line)) {
      cells += rows * width;
      rows = 0;
      width = 0;
      continue;
    }
    rows += 1;
    // The line under a table's head, which says how wide it is.
    if (/^[>\s|:-]*$/.test(line)) width = Math.max(width, line.split("|").length);
  }
  return cells;
}

const isHeading = (token: Token): token is Tokens.Heading => token.type === "heading";

/**
 * The parts of `text`, or undefined where it is too long, too wide or too deep to be drawn. Each of
 * its lines stays one where `areLinesKept`, as in a text written with no thought of Markdown.
 */
export function readMarkdown(text: string, { areLinesKept = false } = {}): Page | undefined {
  if (text.length > MOST_DRAWN || cellsIn(text) > MOST_CELLS) return undefined;
  let blocks: readonly Token[];
  try {
    blocks = new Lexer({ gfm: true, breaks: areLinesKept }).lex(text);
  } catch (error) {
    // Lists or quotes within each other by the thousand.
    if (error instanceof RangeError) return undefined;
    throw error;
  }
  const headings = new Map<Token, Heading>();
  const slugs = new Set<string>();
  /** How many of each slug there are, so that a page of the same heading isn't counted through. */
  const taken = new Map<string, number>();
  for (const block of blocks.filter(isHeading)) {
    const words = wordsOf(block.tokens);
    const plain = slugOf(words);
    let count = taken.get(plain) ?? 0;
    let slug = count === 0 ? plain : `${plain}-${count}`;
    while (slugs.has(slug)) {
      count += 1;
      slug = `${plain}-${count}`;
    }
    taken.set(plain, count + 1);
    slugs.add(slug);
    headings.set(block, { text: words, depth: block.depth, slug });
  }
  const charts = new Map<Token, number>();
  void walkTokens([...blocks], (token) => {
    if (isChart(token)) charts.set(token, charts.size + 1);
  });
  return { blocks, headings, slugs, charts };
}

/**
 * Whether `token` is a block of code that says it is mermaid's. One with a private character isn't:
 * that is where a preset's text has a part Bazhen fills in, which only words can show.
 */
const isChart = (token: Token): boolean =>
  token.type === "code" &&
  /^mermaid(?:\s|$)/i.test(String(token.lang ?? "")) &&
  /^[^\uE000-\uF8FF]*\S[^\uE000-\uF8FF]*$/.test(String(token.text));

/** A heading's words as a link to it says them, as GitHub makes them. */
const slugOf = (words: string) =>
  words
    .trim()
    .toLowerCase()
    .replaceAll(/[^\p{L}\p{M}\p{N}\p{Pc}\- ]/gu, "")
    .replaceAll(" ", "-");

/** What `tokens` say, without how they are drawn. */
export function wordsOf(tokens: readonly Token[]): string {
  return tokens
    .map((token) => {
      if ("tokens" in token && token.tokens !== undefined) return wordsOf(token.tokens);
      if (token.type === "br") return " ";
      const words = "text" in token ? String(token.text) : token.raw;
      return token.type === "text" ? withCharacters(words) : words;
    })
    .join("");
}

const REFERENCE = /&(?:#\d{1,7}|#x[\da-f]{1,6}|[a-z][a-z\d]{1,31});/gi;

/** The character each reference met so far stands for. */
const characters = new Map<string, string>();

/** The character `reference` stands for: it holds no tag, and only its text is taken. */
function characterOf(reference: string): string {
  const known = characters.get(reference);
  if (known !== undefined) return known;
  const read = new DOMParser().parseFromString(reference, "text/html");
  const character = read.documentElement.textContent ?? reference;
  characters.set(reference, character);
  return character;
}

/** `text` with each character reference as its character: `&amp;` is `&`, and what isn't one stays. */
export const withCharacters = (text: string): string => text.replaceAll(REFERENCE, characterOf);
