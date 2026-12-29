/**
 * What `bazhen remote app` says on another computer, and what the app says to it, a line each
 * (`crates/bazhen-protocol/src/remote.rs`, docs/remote.md). All of it comes from outside: a line is
 * read no further than it is understood, and one that can't be ends the reading.
 */
import { VERSION, isVersion, spoken } from "../version.ts";

/** What each line of the command begins with. */
const PREFIX = "bazhen-remote ";
/** The longest line read, in bytes: far past what one of the command's holds. */
export const LINE_MAX = 16_384;
/** The most that is read before the greeting, which what a login there prints comes before. */
export const BEFORE_MAX = 262_144;
/** The most that is read in a minute after it, room for a hundred passes: one is due every 8 minutes. */
export const AFTER_MAX = 65_536;
const MINUTE_MS = 60_000;
const NAME_MAX = 64;
/** The most of a refusal's message that is shown. */
export const MESSAGE_MAX = 300;

/** Who and where the Bazhen on the other computer is. */
export interface Greeting {
  readonly daemonId: string;
  /** Where it serves its page, on that computer's `127.0.0.1`. */
  readonly port: number;
  /** What the person calls that computer; null where they didn't say. */
  readonly name: string | null;
  /** The version this app and that Bazhen both speak. */
  readonly speaks: number;
}

/** What a line says. */
export type Said =
  | { readonly kind: "greeting"; readonly greeting: Greeting }
  | { readonly kind: "pass"; readonly pass: string }
  /** The command goes no further, as `message` tells the person. */
  | { readonly kind: "refused"; readonly code: string; readonly message: string }
  /** The other side's version is too far from this app's: which of the two is to be updated. */
  | { readonly kind: "version"; readonly older: "app" | "bazhen" }
  /** What was said can't be understood. */
  | { readonly kind: "unreadable" };

/** Control characters, those that turn the text around them, and those that draw as nothing. */
const HIDDEN =
  /[\p{Cc}\p{Cs}\u061c\u200b-\u200f\u2028-\u202e\u2060-\u2064\u2066-\u2069\ufeff\u{e0000}-\u{e007f}]/u;

/** What else draws as nothing, but for the two that say how the sign before them is drawn. */
const BLANK = /(?![\ufe0e\ufe0f])[\u2800\p{Default_Ignorable_Code_Point}]/u;

/**
 * `text`, which came from outside, as one line to show, no longer than `most` characters. It is
 * empty where nothing of it shows.
 */
export function shownLine(text: string, most: number): string {
  const line = text.replaceAll(/\s+/g, " ");
  const characters = Array.from(line).filter(
    (character) => !HIDDEN.test(character) && !BLANK.test(character),
  );
  if (!characters.some((character) => /[^\s\ufe0e\ufe0f]/.test(character))) return "";
  const cut = characters.length > most ? [...characters.slice(0, most - 1), "…"] : characters;
  return cut.join("").trim();
}

const UNREADABLE: Said = { kind: "unreadable" };

type Fields = Readonly<Record<string, unknown>>;
const isObject = (value: unknown): value is Fields =>
  typeof value === "object" && value !== null && !Array.isArray(value);

const isName = (name: unknown): name is string =>
  typeof name === "string" &&
  name.trim() !== "" &&
  Array.from(name).length <= NAME_MAX &&
  !HIDDEN.test(name);

function greetingIn({ daemonId, port, name }: Fields, speaks: number): Said {
  const isId = typeof daemonId === "string" && /^host_[0-9a-f]{32}$/.test(daemonId);
  const isPort = typeof port === "number" && Number.isInteger(port) && port > 0 && port < 65_536;
  const isNamed = name === undefined || isName(name);
  if (!isId || !isPort || !isNamed) return UNREADABLE;
  return { kind: "greeting", greeting: { daemonId, port, name: name?.trim() ?? null, speaks } };
}

/** The pass goes into a header, so it holds nothing that could end one. */
const passIn = ({ pass }: Fields): Said =>
  typeof pass === "string" && /^[\w-]{16,512}$/.test(pass) ? { kind: "pass", pass } : UNREADABLE;

function refusalIn({ code, message }: Fields): Said {
  if (typeof code !== "string" || typeof message !== "string") return UNREADABLE;
  return { kind: "refused", code, message: shownLine(message, MESSAGE_MAX) };
}

/** What the JSON of a line says to an app of version `own`; null for a kind of line it doesn't know. */
function saidIn(json: string, own: number): Said | null {
  let line: unknown;
  try {
    line = JSON.parse(json);
  } catch {
    return UNREADABLE;
  }
  if (!isObject(line)) return UNREADABLE;
  const { v, greeting, pass, refused } = line;
  if (!isVersion(v)) return UNREADABLE;
  // First, as every version says a refusal alike.
  if (isObject(refused)) return refusalIn(refused);
  const speaks = spoken(own, v);
  if (typeof speaks === "string") return { kind: "version", older: speaks };
  if (isObject(greeting)) return greetingIn(greeting, speaks);
  if (isObject(pass)) return passIn(pass);
  return [greeting, pass, refused].every((field) => field === undefined) ? null : UNREADABLE;
}

/**
 * Reads the command's output as it comes. The greeting comes first, once, then the passes. Nothing
 * more is read after a refusal, a line that can't be understood, or more in a minute than passes
 * need, as reading takes this computer's time. `own` is the version this app speaks.
 */
export function reader(now: () => number, own = VERSION): (bytes: Uint8Array) => readonly Said[] {
  /** The bytes of the line that hasn't ended. */
  let line: number[] = [];
  /** How much was read before the greeting, or since `since` after it. */
  let count = 0;
  let since = 0;
  let isGreeted = false;
  let isOver = false;

  const understood = (bytes: number[]): Said | null => {
    // Bytes that are no UTF-8 are of no line of ours, which are ASCII but for names.
    const text = new TextDecoder().decode(Uint8Array.from(bytes));
    // What a login prints before the greeting may leave its own last line open.
    const at = isGreeted ? (text.startsWith(PREFIX) ? 0 : -1) : text.indexOf(`${PREFIX}{`);
    if (at === -1) return null;
    const said = saidIn(text.slice(at + PREFIX.length), own);
    if (said === null) return null;
    const isInPlace = said.kind === "greeting" ? !isGreeted : said.kind !== "pass" || isGreeted;
    return isInPlace ? said : UNREADABLE;
  };

  return (bytes) => {
    const all: Said[] = [];
    const say = (said: Said | null) => {
      if (said === null) return;
      all.push(said);
      if (said.kind === "greeting") {
        isGreeted = true;
        count = 0;
        since = now();
      }
      isOver = said.kind !== "greeting" && said.kind !== "pass";
    };
    if (isGreeted && now() - since >= MINUTE_MS) {
      count = 0;
      since = now();
    }
    for (const byte of bytes) {
      if (isOver) break;
      count += 1;
      if (byte === 0x0a) {
        say(understood(line));
        line = [];
      } else {
        line.push(byte);
      }
      const isTooMuch = line.length > LINE_MAX || count > (isGreeted ? AFTER_MAX : BEFORE_MAX);
      if (!isOver && isTooMuch) say(UNREADABLE);
    }
    return all;
  };
}

/**
 * What the app says to be given a pass, and again for each it needs before its time, in the version
 * `speaks` of the greeting: a Bazhen one behind this app doesn't know the app's own.
 */
export const asks = (speaks: number, id: string, name: string): string =>
  `${JSON.stringify({ v: speaks, id, name: shownLine(name, NAME_MAX) })}\n`;
