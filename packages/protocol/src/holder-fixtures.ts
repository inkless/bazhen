import { z } from "zod";
import {
  HOLDER_PROTOCOL_VERSION,
  HolderSpawnSpec,
  hasLoneSurrogate,
  negotiateHolder,
} from "./holder.ts";
import {
  encodeHolderReply,
  encodeHolderRequest,
  type HolderDecoded,
  holderReplyDecoder,
  holderRequestDecoder,
  type UnknownHolderReply,
  type UnknownHolderRequest,
} from "./holder-frame.ts";
import { parseJson } from "./json.ts";

/*
 * The shape of the frames and spawn specs that pin `holder/1` for every other speaker, which
 * `cargo xtask schema` writes from bazhen-holder-proto into `fixtures/holder/<version>/`, and
 * what this codec makes of each, so a test can hold this codec to every version's fixtures.
 */

export const Direction = z.enum(["request", "reply"]);
export type Direction = z.infer<typeof Direction>;

/**
 * A frame as a peer re-encodes it after decoding: the type byte and the binary fields before the
 * body (id, offset, dropped lines) exactly, then the body as a JSON value or as raw bytes. A JSON
 * body is compared as a value, as JavaScript writes integer-like keys first and Rust may write
 * them in any order, so key order is no part of the contract.
 */
const Canonical = z.object({
  head: z.string(),
  json: z.unknown().optional(),
  bytes: z.string().optional(),
});
export type Canonical = z.infer<typeof Canonical>;

const FrameOutcome = z.union([
  z.object({ canonical: Canonical }),
  z.object({ unknown: z.object({ code: z.int(), id: z.int().optional() }) }),
  z.object({ malformed: z.string() }),
]);
export type FrameOutcome = z.infer<typeof FrameOutcome>;

export const FrameFixtures = z.array(
  z.object({ name: z.string(), direction: Direction, hex: z.string(), outcome: FrameOutcome }),
);
export type FrameFixture = z.infer<typeof FrameFixtures>[number];

const SpawnSpecOutcome = z.union([
  z.object({ canonical: z.unknown() }),
  z.object({ noSharedVersion: z.literal(true) }),
  z.object({ invalid: z.string() }),
]);
export type SpawnSpecOutcome = z.infer<typeof SpawnSpecOutcome>;

export const SpawnSpecFixtures = z.array(
  z.object({ name: z.string(), json: z.string(), outcome: SpawnSpecOutcome }),
);
export type SpawnSpecFixture = z.infer<typeof SpawnSpecFixtures>[number];

export const NegotiationFixtures = z.array(
  z.object({
    ours: z.array(z.string()),
    theirs: z.array(z.string()),
    agreed: z.string().nullable(),
  }),
);

export type Intent = "valid" | "unknown" | "malformed";

const hex = (bytes: Uint8Array) =>
  Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");

/** Where each type's body starts, after the type byte, and whether it is JSON. */
const BODY: Record<Direction, Record<string, { at: number; json: boolean }>> = {
  request: {
    hello: { at: 4, json: true },
    snapshot: { at: 4, json: false },
    stats: { at: 4, json: false },
    foreground: { at: 4, json: false },
    close: { at: 4, json: false },
    input: { at: 4, json: false },
    subscribe: { at: 4, json: true },
    resize: { at: 4, json: true },
    signal: { at: 4, json: true },
    respawn: { at: 4, json: true },
    "set-tags": { at: 4, json: true },
    "set-theme": { at: 4, json: true },
    paste: { at: 4, json: true },
    screen: { at: 4, json: true },
  },
  reply: {
    hello: { at: 4, json: true },
    stats: { at: 4, json: true },
    foreground: { at: 4, json: true },
    screen: { at: 4, json: true },
    ok: { at: 4, json: true },
    error: { at: 4, json: true },
    snapshot: { at: 12, json: false },
    data: { at: 8, json: false },
    gap: { at: 0, json: true },
    resized: { at: 0, json: true },
    title: { at: 0, json: true },
    alternate: { at: 0, json: true },
    exited: { at: 0, json: true },
    respawned: { at: 0, json: true },
  },
};

/** A frame's bytes past its length, split as `Canonical` describes. */
function canonical(direction: Direction, type: string, frame: Uint8Array): Canonical {
  const body = BODY[direction][type];
  if (body === undefined) throw new Error(`no body layout for ${direction} ${type}`);
  const rest = frame.subarray(4);
  const head = hex(rest.subarray(0, 1 + body.at));
  const tail = rest.subarray(1 + body.at);
  return body.json
    ? { head, json: parseJson(new TextDecoder().decode(tail)) }
    : { head, bytes: hex(tail) };
}

type Issue = { readonly path?: readonly PropertyKey[]; readonly message?: string };

/** Schema issues as a reviewer checks them against a fixture's name: each path and message. */
const listIssues = (issues: readonly Issue[]) =>
  issues
    .map((issue) => [issue.path?.join("."), issue.message].filter(Boolean).join(": "))
    .join("; ");

/** A decoder's refusal, its schema issues, if any, described without the rest of zod's report. */
function brief(reason: string): string {
  const at = reason.indexOf(": [");
  const issues: unknown = at === -1 ? undefined : parseJson(reason.slice(at + 2));
  return Array.isArray(issues) ? `${reason.slice(0, at)}: ${listIssues(issues)}` : reason;
}

/** The one frame `bytes` hold, or why they were refused. */
function single<F>(name: string, { frames, malformed }: HolderDecoded<F>) {
  if (malformed !== null) return { malformed };
  const [frame, ...more] = frames;
  if (frame === undefined || more.length > 0) {
    throw new Error(`fixture ${name} is ${frames.length} frames, not one`);
  }
  return { frame };
}

interface Judged {
  readonly outcome: FrameOutcome;
  readonly intent: Intent;
}

const refused = (reason: string): Judged => ({
  outcome: { malformed: brief(reason) },
  intent: "malformed",
});

const skipped = ({ code, id }: UnknownHolderRequest | UnknownHolderReply): Judged => ({
  outcome: { unknown: id === undefined ? { code } : { code, id } },
  intent: "unknown",
});

const read = (direction: Direction, type: string, bytes: Uint8Array): Judged => ({
  outcome: { canonical: canonical(direction, type, bytes) },
  intent: "valid",
});

/** What this codec makes of one frame's bytes, read by the decoder for `direction`. */
export function frameOutcome(name: string, direction: Direction, bytes: Uint8Array): Judged {
  if (direction === "request") {
    const decoded = single(name, holderRequestDecoder().push(bytes));
    if ("malformed" in decoded) return refused(decoded.malformed);
    const { frame } = decoded;
    return frame.type === "unknown"
      ? skipped(frame)
      : read(direction, frame.type, encodeHolderRequest(frame));
  }
  const decoded = single(name, holderReplyDecoder().push(bytes));
  if ("malformed" in decoded) return refused(decoded.malformed);
  const { frame } = decoded;
  return frame.type === "unknown"
    ? skipped(frame)
    : read(direction, frame.type, encodeHolderReply(frame));
}

/**
 * How a holder reads the spec on its stdin: `protocol` first, which is frozen, so a spec from a
 * daemon sharing no major is told apart from an invalid one, and the rest of it left unread.
 */
export function readSpawnSpec(json: string): SpawnSpecOutcome {
  const value = parseJson(json);
  if (hasLoneSurrogate(value)) return { invalid: "a lone surrogate" };
  const frozen = HolderSpawnSpec.pick({ protocol: true }).safeParse(value);
  if (!frozen.success) return { invalid: listIssues(frozen.error.issues) };
  if (negotiateHolder([HOLDER_PROTOCOL_VERSION], frozen.data.protocol) === null) {
    return { noSharedVersion: true };
  }
  const spec = HolderSpawnSpec.safeParse(value);
  return spec.success ? { canonical: spec.data } : { invalid: listIssues(spec.error.issues) };
}
