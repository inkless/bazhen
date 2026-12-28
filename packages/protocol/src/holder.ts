import { z } from "zod";
import {
  HOLDER_ERROR_CODES,
  HOLDER_MAX_HISTORY_LINES,
  HOLDER_MAX_REPLY_BYTES,
  HOLDER_MAX_REQUEST_BYTES,
} from "./gen/constants.ts";
import { ProtocolVersion } from "./version.ts";

/**
 * `holder/1`: what the daemon and a `bazhen-holder` say over the holder's Unix socket. Versioned
 * apart from the daemon's protocol, under the same rule: within a major, changes are additive
 * only, and the minor is bumped in the same commit as any addition. It defines its own enums
 * rather than the daemon protocol's, so that one's minor can't change this one's.
 *
 * A connection opens with `hello`: until it is answered the client sends nothing else, and the
 * holder sends only its answer. A first frame that isn't `hello`, or a second `hello`, is answered
 * `invalid`. Neither peer then sends anything newer than the version they agreed on: no new
 * frame, field or enum value. A peer ignores fields it doesn't know and skips replies and events
 * it doesn't know; the holder answers a request type in its range that it doesn't know with
 * `error` coded `unknown-request`, whose `request` is the type byte, as `0x2a`. A request whose
 * body isn't UTF-8 JSON that passes its schema is answered `error` coded `invalid`, and its
 * connection closed; any other frame that fails, a type byte outside the requests' range
 * included, closes it at once. A holder answers a connection's requests in the order it read them.
 * String limits count UTF-8 bytes.
 *
 * Frozen in every major, because it is how two peers find out what they share:
 * - the frame layout, the u32 request id and the type-byte ranges;
 * - the rule that nothing but `hello` and its answer passes before `hello` is answered;
 * - the `hello` request's `protocol`, the hello reply's `version` and `protocol`, and the spawn
 *   spec's `protocol`. Each side reads these first; the rest of a `hello` is read in the schema
 *   of the agreed version's major. A client can't know which of its majors the holder will
 *   agree on, so the rest of its `hello` must satisfy the schema of every major it lists;
 * - `error`, and its codes `no-shared-version` and `invalid`.
 *
 * This is the version this codec implements, and the one its `hello` claims: a test holds it to
 * bazhen-holder-proto's, so a bump there fails until the codec speaks what the bump adds.
 */
export const HOLDER_PROTOCOL_VERSION = "1.9";

/**
 * The frame limits, the most history lines and the error codes `error` carries are
 * bazhen-holder-proto's, as `cargo xtask schema` writes them. The codec claims none of them in
 * `hello`, and reads an error code it doesn't know as a string.
 */
export {
  HOLDER_ERROR_CODES,
  HOLDER_MAX_HISTORY_LINES,
  HOLDER_MAX_REPLY_BYTES,
  HOLDER_MAX_REQUEST_BYTES,
};

/** Byte limits, in UTF-8 bytes, that both peers enforce on strings. */
export const HOLDER_VERSION_MAX_BYTES = 32;
export const HOLDER_TAG_NAME_MAX_BYTES = 64;
export const HOLDER_TAG_VALUE_MAX_BYTES = 1024;

/** Bounds that keep a terminal's snapshot within the reply cap in all but the worst cases. */
export const HOLDER_MAX_COLS = 1000;
export const HOLDER_MAX_ROWS = 1000;

/**
 * The highest version a peer speaks in each major it supports. Within a major every minor speaks
 * everything older, so one version per major says it all. Frozen, so read leniently: an entry
 * this build can't parse is skipped by `negotiateHolder`, not refused with the frame.
 */
export const HolderVersions = z.array(utf8(HOLDER_VERSION_MAX_BYTES)).min(1).max(16);
export type HolderVersions = z.infer<typeof HolderVersions>;

/**
 * In a `u` regex a surrogate pair is one code point, so only a half on its own matches. Not
 * `isWellFormed()`: the web bundle targets browsers that predate it.
 */
const LONE_SURROGATE = /\p{Cs}/u;

/**
 * True when any string in a peer's JSON, an object key included, holds a lone surrogate, which
 * JSON can carry and UTF-8 can't. A Rust peer refuses such a body on parse, even in a field it
 * would ignore, so a decoder here refuses it before any schema strips that field. Walked without
 * recursion: the JSON is the peer's, and its depth is whatever it sent.
 */
export function hasLoneSurrogate(json: unknown): boolean {
  const pending: unknown[] = [json];
  while (pending.length > 0) {
    const value = pending.pop();
    if (typeof value === "string" && LONE_SURROGATE.test(value)) return true;
    if (Array.isArray(value)) {
      for (const item of value) pending.push(item);
    } else if (typeof value === "object" && value !== null) {
      for (const [key, field] of Object.entries(value)) {
        if (LONE_SURROGATE.test(key)) return true;
        pending.push(field);
      }
    }
  }
  return false;
}

/**
 * Any string a peer in another language can hold: one with a lone surrogate is refused, the same
 * by every peer.
 */
function wellFormed() {
  return z.string().refine((value) => !LONE_SURROGATE.test(value), "a lone surrogate");
}

/**
 * A string of at most `max` UTF-8 bytes, as a Rust peer measures it. JSON Schema can only count
 * characters, so the published schema states the limit in its description instead of a
 * `maxLength` a peer would read as characters.
 */
function utf8(max: number, min = 0) {
  const encoder = new TextEncoder();
  return wellFormed()
    .min(min)
    .refine((text) => encoder.encode(text).length <= max, `at most ${max} UTF-8 bytes`)
    .describe(`At most ${max} UTF-8 bytes.`);
}

const topMinors = (versions: readonly string[]) => {
  const tops = new Map<number, number>();
  for (const version of versions) {
    if (!ProtocolVersion.safeParse(version).success) continue;
    const [major = -1, minor = -1] = version.split(".").map(Number);
    // A part too long for a safe integer would read as another number, or print as an exponent.
    if (!(Number.isSafeInteger(major) && Number.isSafeInteger(minor))) continue;
    tops.set(major, Math.max(minor, tops.get(major) ?? minor));
  }
  return tops;
};

/**
 * The version two peers both speak: the highest major they share, at the lower of their two
 * minors in it. Null when they share no major, as with a holder older than any major the daemon
 * still serves.
 */
export function negotiateHolder(ours: readonly string[], theirs: readonly string[]): string | null {
  const mine = topMinors(ours);
  const peer = topMinors(theirs);
  const shared = [...mine.keys()].filter((major) => peer.has(major));
  if (shared.length === 0) return null;
  const major = Math.max(...shared);
  return `${major}.${Math.min(mine.get(major) ?? 0, peer.get(major) ?? 0)}`;
}

/**
 * Whether `agreed`, the version a holder and this build settled on, is of an older major than
 * `ours`: one the daemon still serves, but whose terminal needs a restart to reach the current.
 */
export function isOlderHolderMajor(
  agreed: string,
  ours: string = HOLDER_PROTOCOL_VERSION,
): boolean {
  const [theirs] = topMinors([agreed]).keys();
  const [mine] = topMinors([ours]).keys();
  return theirs !== undefined && mine !== undefined && theirs < mine;
}

/** The version that added `paste`, the gated paste. */
export const HOLDER_PASTE_VERSION = "1.3";

/**
 * Whether `agreed`, the version a holder and this build settled on, has `paste`: one of its
 * major at least as new as `HOLDER_PASTE_VERSION`. A major that comes after it says for itself,
 * so until it does, false.
 */
export function holderHasPaste(agreed: string): boolean {
  return negotiateHolder([agreed], [HOLDER_PASTE_VERSION]) === HOLDER_PASTE_VERSION;
}

/** The version that added `screen`, the plain-text screen read. */
export const HOLDER_SCREEN_VERSION = "1.4";

/** Whether `agreed` has `screen`, as `holderHasPaste` reads it for `paste`. */
export function holderHasScreen(agreed: string): boolean {
  return negotiateHolder([agreed], [HOLDER_SCREEN_VERSION]) === HOLDER_SCREEN_VERSION;
}

/**
 * A byte offset in the terminal's output since its generation began. Safe integers only, the
 * same as a binary frame's u64 offset is held to when decoded.
 */
const Offset = z.int().nonnegative();
const Count = z.int().nonnegative();
const Pid = z.int().positive();
/** Epoch seconds, as `ps -o lstart` gives a process's start, so a pid can be checked for reuse. */
const StartTime = z.int().nonnegative();
/** Up to the maximum; the holder clamps a size too small to use, a zero included. */
const Cols = z.int().min(0).max(HOLDER_MAX_COLS);
const Rows = z.int().min(0).max(HOLDER_MAX_ROWS);

export const HolderSize = z.object({ cols: Cols, rows: Rows });
export type HolderSize = z.infer<typeof HolderSize>;

export const HOLDER_RESERVED_TAG_NAMES = ["__proto__", "constructor", "prototype"] as const;

/**
 * An environment variable a JavaScript record drops without a word, so the daemon could never
 * send it: refused instead, the same by every peer. Other names that are an object's own, such
 * as `constructor`, survive a record and are an environment's to use.
 */
export const HOLDER_RESERVED_ENV_NAMES = ["__proto__"] as const;

/**
 * A record that refuses `names` as keys rather than lose them, as a JavaScript record can, or
 * hand them to a peer that reads the record into a plain object.
 */
function refusingKeys<T extends z.ZodType>(what: string, names: readonly string[], record: T) {
  return z
    .preprocess((value, ctx) => {
      for (const name of names) {
        if (typeof value === "object" && value !== null && Object.hasOwn(value, name)) {
          ctx.addIssue({ code: "custom", message: `${what} ${name} is reserved` });
        }
      }
      return value;
    }, record)
    .describe(`${what[0]?.toUpperCase()}${what.slice(1)}s ${names.join(", ")} are refused.`);
}

/**
 * Whatever the daemon writes beside a terminal so it can rebuild the terminal's links from the
 * holder alone. The holder stores and echoes them and reads none: their meaning is the daemon's.
 */
export const HolderTags = refusingKeys(
  "tag name",
  HOLDER_RESERVED_TAG_NAMES,
  z.record(utf8(HOLDER_TAG_NAME_MAX_BYTES, 1), utf8(HOLDER_TAG_VALUE_MAX_BYTES)),
);
export type HolderTags = z.infer<typeof HolderTags>;

export const HolderSignal = z.enum(["SIGINT", "SIGTERM", "SIGHUP", "SIGKILL"]);
export type HolderSignal = z.infer<typeof HolderSignal>;

/**
 * The background a program is told it is drawn on, when it asks (OSC 10 and 11), in the colours
 * `TERMINAL_COLOURS` gives it. A terminal with no theme is told dark, as the daemon draws one.
 */
export const HolderTheme = z.enum(["light", "dark"]);
export type HolderTheme = z.infer<typeof HolderTheme>;

/** A colour's red, green and blue. */
const Rgb = z.tuple([z.int().min(0).max(255), z.int().min(0).max(255), z.int().min(0).max(255)]);

/**
 * The colours a terminal is drawn in, over its theme's own: what a program that asks is told, the
 * first sixteen of the palette (OSC 4) too, and that they changed, if it asked to be told so. Since
 * 1.9; a holder before it ignores them.
 */
export const HolderPalette = z.object({
  text: Rgb,
  background: Rgb,
  ansi: z.array(Rgb).length(16),
});
export type HolderPalette = z.infer<typeof HolderPalette>;

/** How a child ended: with a code, by a signal named as in `SIGTERM`, or in a way not known. */
export const HolderExitStatus = z.discriminatedUnion("type", [
  z.object({ type: z.literal("exited"), code: z.int() }),
  z.object({ type: z.literal("signalled"), signal: wellFormed() }),
  z.object({ type: z.literal("unknown") }),
]);
export type HolderExitStatus = z.infer<typeof HolderExitStatus>;

/** Names the holder's socket file, so it stays a plain file name. */
const TerminalId = z.string().regex(/^[A-Za-z0-9_-]{1,64}$/);

/**
 * What a terminal runs. `respawn` replaces it, keeping the terminal, its tags and its size, on a
 * fresh PTY, so no mode the old program set reaches the new one. Only a child whose exit has been
 * published is replaced, or the respawn is refused `running`; its `generation` must be above the
 * current one, or it is refused `stale-generation`.
 */
export const HolderProcessSpec = z.object({
  argv: z.array(wellFormed()).min(1),
  cwd: wellFormed().min(1),
  env: refusingKeys(
    "environment name",
    HOLDER_RESERVED_ENV_NAMES,
    z.record(wellFormed(), wellFormed()),
  ),
  generation: Count,
  theme: HolderTheme.optional(),
  palette: HolderPalette.optional(),
});
export type HolderProcessSpec = z.infer<typeof HolderProcessSpec>;

/**
 * The caps a contained holder puts on its child and everything the child starts, in a cgroup of
 * their own beside its own: the child's cap kills only what is under it, while the holder answers
 * on, out of its reach. A cap left out is no cap. Since holder/1.6.
 */
export const HolderContainment = z.object({
  memoryMax: Count.optional(),
  swapMax: Count.optional(),
});
export type HolderContainment = z.infer<typeof HolderContainment>;

/**
 * What a holder reads from its stdin when the daemon starts it: never argv, which `ps` shows. A
 * holder that shares no major with `protocol`, the daemon's versions, exits without starting.
 * `containment` is there only for a holder started in a terminal's scope.
 */
export const HolderSpawnSpec = HolderProcessSpec.extend({
  protocol: HolderVersions,
  terminalId: TerminalId,
  socket: wellFormed().min(1),
  tags: HolderTags,
  size: HolderSize,
  historyLines: Count.max(HOLDER_MAX_HISTORY_LINES).default(10_000),
  containment: HolderContainment.optional(),
});
export type HolderSpawnSpec = z.infer<typeof HolderSpawnSpec>;

/**
 * Opens every connection, with the versions the client speaks. The holder answers with the
 * version they agree on, or with `error` coded `no-shared-version` and then closes. `writer` asks
 * for the one slot whose `input` and `resize` the holder takes; the reply says whether this
 * connection got it.
 */
export const HolderHelloRequest = z.object({
  protocol: HolderVersions,
  writer: z.boolean().optional(),
});

/** What every major reads of a `hello` request, before it knows which major the rest is in. */
export const HolderHelloFrozen = HolderHelloRequest.pick({ protocol: true });
export type HolderHelloRequest = z.infer<typeof HolderHelloRequest>;

/**
 * Output from `from` on. A `snapshot` sent while subscribed moves the subscription to its offset
 * as it goes out, so the output after it never runs from before it, and a `subscribe` without
 * `from` straight after such a snapshot is only answered `ok`. Without `from`, from the offset of
 * a `snapshot` the connection was answered just before, even when the snapshot's size held this
 * request back while output went on; with no snapshot just before, from the holder's offset as
 * it reads the request. One after a snapshot that a respawn has since overtaken is refused
 * `stale-generation`: the old child's output after the snapshot is gone, so the client snapshots
 * again. An offset means something only in its generation, so `from` names both: one that
 * crossed a respawn is refused `stale-generation` rather than resuming at that offset of the new
 * child's output. A `from` the ring no longer holds is answered `ok`, then `gap` up to what it
 * holds, then output; one past the holder's offset is refused `out-of-range`. A connection has
 * one subscription: subscribing again moves it, once the output and events owed under the old
 * one have gone. A subscription ends with its connection's input.
 */
export const HolderSubscribeRequest = z.object({
  from: z.object({ generation: Count, offset: Offset }).optional(),
});
export type HolderSubscribeRequest = z.infer<typeof HolderSubscribeRequest>;

/**
 * Sent to the child's process group, which the child leads, not to the PTY's foreground group.
 * With `generation` (since 1.5), refused `stale-generation` once a respawn has replaced that
 * child; without it, sent to whichever child runs.
 */
export const HolderSignalRequest = z.object({ signal: HolderSignal, generation: Count.optional() });
export type HolderSignalRequest = z.infer<typeof HolderSignalRequest>;

export const HolderSetTagsRequest = z.object({ tags: HolderTags });
export type HolderSetTagsRequest = z.infer<typeof HolderSetTagsRequest>;

/** Null is a terminal with no theme, which is told dark, as at spawn. */
export const HolderSetThemeRequest = z.object({
  theme: HolderTheme.nullable(),
  palette: HolderPalette.optional(),
});
export type HolderSetThemeRequest = z.infer<typeof HolderSetThemeRequest>;

/**
 * Whether a character is a C0 or C1 control or DEL: a key, such as Enter, or the start of a
 * sequence, not text. Every one is a single UTF-16 unit.
 */
export const hasControl = (text: string) => {
  for (let i = 0; i < text.length; i++) {
    const code = text.charCodeAt(i);
    if (code < 0x20 || (code >= 0x7f && code <= 0x9f)) return true;
  }
  return false;
};

/**
 * Types `text` into the child as a paste, without Enter, only if the program would read it as
 * text now; the holder decides, in one turn, with nothing read from any connection between its
 * checks and the queueing. Marked with the bracketed-paste sequences when `brackets` is true or
 * the program has turned bracketed paste (mode 2004) on; unmarked, it may arrive as keys, so it
 * must then be printable ASCII. Text holding a control character is refused: a newline would be
 * Enter, and an ESC could end the marked paste early. Needs no writer slot: it is taken only when
 * no input waits for the child, so it never lands inside a writer's frame.
 *
 * Answered, in this order: `stale-generation` when `generation` isn't the current child's;
 * `exited` when the child has exited; `not-ready` when the program wouldn't read it as text (its
 * input waits unread, or it reads in canonical mode, or another group holds the terminal's
 * foreground); `unavailable` when unmarked and the holder's engine has failed for good, so the
 * mode is unknown; else `ok`, with the text queued ahead of any input read after it. No refusal
 * types any of it, and none quotes it. Since 1.3.
 */
export const HolderPasteRequest = z
  .object({
    generation: Count,
    text: wellFormed()
      .refine((text) => !hasControl(text), "a control character")
      .describe(
        "No C0 or C1 control or DEL; with `brackets` false, printable ASCII (0x20-0x7e) only.",
      ),
    brackets: z.boolean(),
  })
  .refine(
    ({ text, brackets }) => brackets || /^[\x20-\x7e]*$/u.test(text),
    "unmarked text beyond printable ASCII",
  );
export type HolderPasteRequest = z.infer<typeof HolderPasteRequest>;

export const HolderHelloReply = z.object({
  /** The version agreed on, in which both sides speak from here on. */
  version: ProtocolVersion,
  /** Every version the holder speaks, as `bazhen doctor` shows it. */
  protocol: HolderVersions,
  terminalId: TerminalId,
  tags: HolderTags,
  generation: Count,
  holderPid: Pid,
  holderStart: StartTime,
  childPid: Pid,
  childStart: StartTime,
  /** How the child ended; null while it runs. */
  exit: HolderExitStatus.nullable(),
  size: HolderSize,
  offset: Offset,
  title: wellFormed(),
  alternate: z.boolean(),
  historyLines: Count,
  writer: z.boolean(),
  /**
   * False once the holder's terminal engine has failed for good: the terminal still runs, but
   * the holder answers no program's queries and serves no `snapshot`. Since 1.2.
   */
  engine: z.boolean().optional(),
  /**
   * Whether a writer has set the terminal's size: false while it still has the one it was spawned
   * at. Since 1.8; a holder before it leaves it out.
   */
  sized: z.boolean().optional(),
});
export type HolderHelloReply = z.infer<typeof HolderHelloReply>;

/** What every major reads of a hello reply first, to know which major's schema the rest is in. */
export const HolderHelloReplyFrozen = HolderHelloReply.pick({ version: true, protocol: true });

/** Memory per terminal, as `bazhen doctor` shows it. `rss` is null where the OS won't say. */
export const HolderStats = z.object({
  engineBytes: Count,
  rss: Count.nullable(),
  ringBytes: Count,
  historyLines: Count,
  /**
   * Attempts to replace a failed terminal engine with an empty one, at most the holder's
   * `MOST_ENGINE_RESETS`: a failure after those is given up on, which `hello`'s `engine: false`
   * marks. Since 1.2.
   */
  engineResets: Count.optional(),
});
export type HolderStats = z.infer<typeof HolderStats>;

/**
 * The PTY's foreground group, from its master, with start times. The daemon reads each one's
 * command and cwd itself, after checking the start time against a reused pid.
 */
export const HolderForeground = z.object({
  childPid: Pid,
  childStart: StartTime,
  pgid: Pid,
  pgidStart: StartTime,
});
export type HolderForeground = z.infer<typeof HolderForeground>;

/**
 * Reads the screen shown as plain text, after the newest `history` rows of the main screen's
 * history, 10 000 at most however many are asked for. Needs no writer slot, and is answered after
 * the child has exited too. Answered `unavailable` when the holder's engine has failed for good,
 * and `snapshot-too-large` when the screen alone passes the holder's cap on the text. Since 1.4.
 */
export const HolderScreenRequest = z.object({ history: Count });
export type HolderScreenRequest = z.infer<typeof HolderScreenRequest>;

/**
 * The screen as text: a line a row, each ended by `\n`, with no other control, so it can be
 * printed to a terminal as it is. History gives way to the holder's cap first, its oldest rows;
 * `history` is how many rows of the text are history. Since 1.4.
 */
export const HolderScreen = z.object({
  text: wellFormed()
    .refine((text) => !hasControl(text.replaceAll("\n", "")), "a control character")
    .describe("No C0 or C1 control or DEL but the newline ending each row."),
  history: Count,
});
export type HolderScreen = z.infer<typeof HolderScreen>;

/**
 * The subscriber isn't sent `[from, to)`: the ring no longer holds it, or the subscriber was owed
 * more `resized` than the holder keeps for one that lags. Either way it snapshots again.
 */
export const HolderGap = z.object({ from: Offset, to: Offset });
export type HolderGap = z.infer<typeof HolderGap>;

export const HolderResized = z.object({ offset: Offset, cols: Cols, rows: Rows });
export type HolderResized = z.infer<typeof HolderResized>;

export const HolderTitle = z.object({ offset: Offset, text: wellFormed() });
export type HolderTitle = z.infer<typeof HolderTitle>;

export const HolderAlternate = z.object({ offset: Offset, on: z.boolean() });
export type HolderAlternate = z.infer<typeof HolderAlternate>;

/**
 * The child of `generation` ended. A subscription ends with it, after the last of the output: a
 * connection sent it before subscribing, as every open one is when the exit is published, is sent
 * it again after its subscription's `ok`, and output can follow the first. A consumer takes the
 * first of a generation's and ignores the rest.
 */
export const HolderExited = z.object({ generation: Count, status: HolderExitStatus });
export type HolderExited = z.infer<typeof HolderExited>;

/**
 * A new child runs in the terminal. In order, on every connection past `hello`: the old
 * generation's output and its child's `exited`, then this, then the new child's output from
 * offset 0, where a subscription goes on; no `data` or `gap` spans it. Output can follow the old
 * child's `exited`, from what its session left running, until this. A reply sent after this one,
 * the respawn's `ok` included, is of the new generation.
 *
 * The holder's screen starts the new generation as a mirror of it must: it leaves the alternate
 * screen, pushes the main screen's rows into history as `CSI 2 J` does, and resets as RIS does but
 * keeps its history. A mirror whose reset clears its history, as xterm.js's RIS and `reset()` do,
 * snapshots again instead of resetting, so it keeps the old child's last screen.
 *
 * `scrolled` (since 1.7) is how many of the main screen's rows, from its top, went into history.
 * A mirror whose `CSI 2 J` erases in place, as xterm.js's does by default, line-feeds as many at
 * the foot of its screen, after its margins are reset, before it erases the screen, to keep the
 * same rows. A holder before 1.7 leaves it out, and its mirrors keep none.
 */
export const HolderRespawned = z.object({
  generation: Count,
  childPid: Pid,
  childStart: StartTime,
  scrolled: Rows.optional(),
});
export type HolderRespawned = z.infer<typeof HolderRespawned>;

export const HolderRequestName = z.enum([
  "hello",
  "snapshot",
  "subscribe",
  "input",
  "resize",
  "stats",
  "close",
  "signal",
  "foreground",
  "respawn",
  "set-tags",
  "set-theme",
  "paste",
  "screen",
]);
export type HolderRequestName = z.infer<typeof HolderRequestName>;

/**
 * Each request's type byte. Never renumber one or give it to another request: a type byte means
 * the same in every version. `0x05` and its reply's `0x85` are never given: the fixtures of 1.0 to
 * 1.3, which every build must still read, send them as types no build knows. A request with a
 * reply of its own is `0x01`–`0x3f`, so that reply's byte stays below the events; a request
 * without one is `0x40`–`0x7f`.
 *
 * Every request gets one answer under its id, except `input`, which gets one only when refused:
 * - `hello`, `snapshot`, `stats`, `foreground`, `screen`: their own reply, or `error`;
 * - `subscribe`, `resize`, `signal`, `respawn`, `set-tags`, `set-theme`, `paste`: `ok`, or
 *   `error`;
 * - `input`: nothing, or `error` (`not-writer`, `input-full`, `exited`);
 * - `close`: `ok`; then the holder hangs up the child's process group, kills it if it outlives a
 *   grace period, removes its socket and exits, ending every connection.
 */
export const HOLDER_REQUEST_CODES = {
  hello: 0x01,
  snapshot: 0x02,
  stats: 0x03,
  foreground: 0x04,
  screen: 0x06,
  subscribe: 0x40,
  input: 0x41,
  resize: 0x42,
  close: 0x43,
  signal: 0x44,
  respawn: 0x45,
  "set-tags": 0x46,
  "set-theme": 0x47,
  paste: 0x48,
} as const satisfies Record<HolderRequestName, number>;

/** The `request` of `ok` and `error` names the request answered, for logs: its id says which. */
export const HolderOk = z.object({ request: wellFormed() });
export type HolderOk = z.infer<typeof HolderOk>;

/**
 * `code` is one of `HOLDER_ERROR_CODES` in this version. A peer meets codes newer than it knows, so
 * it is read as a string and an unknown one treated as `failed`.
 */
export const HolderError = z.object({
  request: wellFormed(),
  code: wellFormed(),
  message: wellFormed(),
  /** The holder's versions, with `no-shared-version`, for `bazhen doctor` to show. */
  protocol: HolderVersions.optional(),
});
export type HolderError = z.infer<typeof HolderError>;

/**
 * Each reply's and event's type byte, under the same rule. `data` and `gap` go to the connection
 * subscribed; the other events to every connection past `hello`. The ranges say whether a frame carries
 * a request's id, so a peer can tell even of a type it doesn't know: a request's own reply is its
 * type byte with the top bit set (`0x81`–`0xbf`); events, which carry none, are `0xc0`–`0xef`;
 * `ok` and `error`, which answer any request, are `0xf0`–`0xff`.
 */
export const HOLDER_REPLY_CODES = {
  hello: 0x81,
  snapshot: 0x82,
  stats: 0x83,
  foreground: 0x84,
  screen: 0x86,
  data: 0xc0,
  gap: 0xc1,
  resized: 0xc2,
  title: 0xc3,
  alternate: 0xc4,
  exited: 0xc5,
  respawned: 0xc6,
  ok: 0xf0,
  error: 0xf1,
} as const;
export type HolderReplyName = keyof typeof HOLDER_REPLY_CODES;
