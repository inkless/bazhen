/**
 * The rules the Rust protocol's schema names, which no JSON Schema keyword states:
 * `x-bazhen-check`, a name or several, each of which `cargo xtask schema` writes as
 * `.refine(checks.<name>, checks.<name>.message)`, and on a record `x-bazhen-transform`, written
 * as `z.preprocess(checks.<name>, record)`. It fails on a name this module doesn't export or an
 * export no schema names. Each message is the one the protocol's own schema refuses with.
 */

import type { z } from "zod";
import { hasControl, hasLoneSurrogate } from "./holder.ts";
import { COMMAND_LINE_MAX_BYTES } from "./shells.ts";
import { TASK_NOTE_MAX_BYTES, titleSafe } from "./tasks.ts";
import { viewRowsRule } from "./view-rows.ts";
import {
  BRIEF_TEXT_RULE,
  DENIAL_REASON_RULE,
  INVISIBLE,
  MESSAGE_TEXT_RULE,
  REASON_ON_DENIAL_RULE,
  noteSafe,
  saysWhy,
  showable,
  whyOnlyWithDenial,
} from "./text.ts";

const encoder = new TextEncoder();

/** In a `u` regex a surrogate pair is one code point, so only a half on its own matches. */
const LONE_SURROGATE = /\p{Cs}/u;

/** `test`, carrying the message a value it refuses is refused with. */
function check<T>(message: string, test: (value: T) => boolean) {
  return Object.assign((value: T) => test(value), { message });
}

/** A string a peer in another language can hold: a lone surrogate has no UTF-8. */
export const wellFormed = check("a lone surrogate", (text: string) => !LONE_SURROGATE.test(text));

/** A string a Rust peer holds in at most `max` UTF-8 bytes. */
function utf8AtMost(max: number) {
  return check(`at most ${max} UTF-8 bytes`, (text: string) => encoder.encode(text).length <= max);
}

export const utf8AtMost32Bytes = utf8AtMost(32);
export const utf8AtMost64Bytes = utf8AtMost(64);
export const utf8AtMost1024Bytes = utf8AtMost(1024);

/** Text with no C0 or C1 control or DEL. */
export const noControl = check("a control character", (text: string) => !hasControl(text));

/** A screen's text: no C0 or C1 control or DEL but the newline ending each row. */
export const screenText = check(
  "a control character",
  (text: string) => !hasControl(text.replaceAll("\n", "")),
);

/** A paste unmarked by brackets may arrive as keys, so it holds printable ASCII only. */
export const unmarkedPasteIsAscii = check(
  "unmarked text beyond printable ASCII",
  ({ text, brackets }: { text: string; brackets: boolean }) =>
    brackets || /^[\x20-\x7e]*$/u.test(text),
);

/**
 * Refuses an own `__proto__` key, which `JSON.parse` makes and zod's record skips without a word;
 * a Rust peer reads it as any other key, so the record would lose what the peer sent.
 */
export function refusingOwnProto(value: unknown, ctx: z.core.$RefinementCtx) {
  if (typeof value === "object" && value !== null && Object.hasOwn(value, "__proto__")) {
    ctx.addIssue({ code: "custom", message: "__proto__ is reserved" });
  }
  return value;
}

/** A list's size an app asks of a view: a step of 20, so a few instances of a view serve all. */
export const listStep = check(
  "a list's size goes in steps of 20",
  (size: number) => size % 20 === 0,
);

/** A view body's rows each have a string id, none two in one list: what `ViewBody::new` holds. */
export const viewBodyRows = check(
  "each row has a string id, unique in its list",
  (body: { lists: Readonly<Record<string, readonly Readonly<Record<string, unknown>>[]>> }) =>
    viewRowsRule(body.lists) === undefined,
);

/** A title a request gives a task, once trimmed: `NewTaskTitle`'s rule. */
export const newTaskTitle = check(
  "a title can't hold control characters, bidirectional overrides or invisible ones",
  titleSafe,
);

/** A name a person gives a shell, once trimmed: `ShellName`'s rule. */
export const shellName = check(
  "a shell's name can't hold control characters or bidirectional overrides",
  (name: string) => showable(name),
);

/** A name a person gives this computer, once trimmed: `OwnComputerName`'s rule. */
export const ownComputerName = check(
  "a computer's name can't hold control characters, bidirectional overrides or invisible ones",
  titleSafe,
);

/** What a person calls a computer, of which a command can hold something: `computer_name`'s rule. */
export const nameInACommand = check(
  "a name has a letter from a to z or a digit, for agents to write to it by",
  (name: string) => /[A-Za-z0-9]/.test(name) && !hasLoneSurrogate(name),
);

/** A command line the user kept in their history, which one starting with a space isn't. */
export const commandLineInHistory = check(
  "a line starting with a space is kept out of history, so it isn't kept",
  (line: string) => !line.startsWith(" "),
);

/** A command line with no control character, bidirectional override or lone surrogate. */
export const commandLineShowable = check(
  "a command line can't hold control characters or bidirectional overrides",
  (line: string) => showable(line) && !hasLoneSurrogate(line),
);

/** A command line with no character that draws as nothing. */
export const commandLineVisible = check(
  "a command line can't hold a character that draws as nothing",
  (line: string) => !INVISIBLE.test(line),
);

/** A command line within its UTF-8 budget. */
export const commandLineBytes = check(
  `a command line is at most ${COMMAND_LINE_MAX_BYTES} bytes`,
  (line: string) => encoder.encode(line).length <= COMMAND_LINE_MAX_BYTES,
);

/** A task note within its UTF-8 budget. */
export const taskNoteBytes = check(
  `a note is at most ${TASK_NOTE_MAX_BYTES} UTF-8 bytes`,
  (text: string) => encoder.encode(text).length <= TASK_NOTE_MAX_BYTES,
);

/** Text fit for a note: a task's, or what the one who finishes it says of it. */
export const noteText = check(
  "a note can't hold control characters but newline and tab, or invisible characters",
  noteSafe,
);

/** A message's body, which is mailed to an agent: what a note may hold, at a message's length. */
export const messageText = check(MESSAGE_TEXT_RULE, noteSafe);

/** A new task's brief, which is mailed to whoever is given the task: what a note may hold. */
export const briefText = check(BRIEF_TEXT_RULE, noteSafe);

/** Why an approval was denied, which the agent is given: a message's text, not all blank. */
export const denialReason = check(DENIAL_REASON_RULE, saysWhy);

/** Only a denial says why. */
export const reasonOnDenial = check(REASON_ON_DENIAL_RULE, whyOnlyWithDenial);

/** Which harnesses take each permission mode a launch may ask for; `ask` any. */
const PERMISSION_MODE_HARNESSES: ReadonlyMap<string, readonly unknown[]> = new Map([
  ["acceptEdits", ["claude-code", "opencode"]],
  ["plan", ["claude-code", "opencode"]],
  ["auto", ["claude-code", "codex"]],
  ["readOnly", ["codex"]],
]);

/** A launch asks only for a permission mode its harness has. */
export const permissionModeFitsHarness = check(
  "permissionMode is one its harness takes: ask, or acceptEdits, plan and auto for claude-code, auto and readOnly for codex, acceptEdits and plan for opencode",
  (request: { harness?: unknown; permissionMode?: unknown }) =>
    typeof request.permissionMode !== "string" ||
    request.permissionMode === "ask" ||
    PERMISSION_MODE_HARNESSES.get(request.permissionMode)?.includes(request.harness) === true,
);

/** A shell linked to an agent opens in the agent's directory, so it takes no `cwd`. */
export const linkedShellTakesNoCwd = check(
  "a linked shell opens in its agent's directory, so it takes no cwd",
  (request: { linkedAgentId?: unknown; cwd?: unknown }) =>
    request.linkedAgentId === undefined || request.cwd === undefined,
);
