import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { createHash } from "node:crypto";
import { describe, expect, it } from "vitest";
import {
  HOLDER_ERROR_CODES,
  HOLDER_MAX_COLS,
  HOLDER_MAX_HISTORY_LINES,
  HOLDER_MAX_REPLY_BYTES,
  HOLDER_MAX_REQUEST_BYTES,
  HOLDER_MAX_ROWS,
  HOLDER_PROTOCOL_VERSION,
  HOLDER_REPLY_CODES,
  HOLDER_REQUEST_CODES,
  HOLDER_RESERVED_ENV_NAMES,
  HOLDER_RESERVED_TAG_NAMES,
  HOLDER_TAG_NAME_MAX_BYTES,
  HOLDER_TAG_VALUE_MAX_BYTES,
  HOLDER_VERSION_MAX_BYTES,
  HolderError,
  HolderSpawnSpec,
  negotiateHolder,
} from "../packages/protocol/src/holder.ts";
import {
  type FrameFixture,
  FrameFixtures,
  type FrameOutcome,
  frameOutcome,
  NegotiationFixtures,
  readSpawnSpec,
  type SpawnSpecFixture,
  SpawnSpecFixtures,
  type SpawnSpecOutcome,
} from "../packages/protocol/src/holder-fixtures.ts";
import { EVENT_FRAME_MAX_BYTES } from "../packages/protocol/src/events.ts";
import { protocolId } from "../packages/protocol/src/id.ts";
import { HISTORY_LINES, STREAM_FRAME_MAX_BYTES } from "../packages/protocol/src/stream.ts";
import { TERMINAL_COLOURS } from "../packages/protocol/src/theme.ts";

const root = fileURLToPath(new URL("../packages/protocol/fixtures/holder/", import.meta.url));
const versions = readdirSync(root).toSorted((a, b) => a.localeCompare(b));
const read = (version: string, name: string): unknown =>
  JSON.parse(readFileSync(join(root, version, name), "utf8"));
const frames = (version: string) =>
  existsSync(join(root, version)) ? FrameFixtures.parse(read(version, "frames.json")) : [];
const specs = (version: string) => SpawnSpecFixtures.parse(read(version, "spawn-specs.json"));
const negotiations = (version: string) =>
  NegotiationFixtures.parse(read(version, "negotiation.json"));

const fromHex = (hex: string) =>
  Uint8Array.from(hex.match(/../g) ?? [], (byte) => Number.parseInt(byte, 16));
const label = (fixture: FrameFixture) => `${fixture.direction} ${fixture.name}`;
const outcomeOf = (fixture: FrameFixture) =>
  frameOutcome(fixture.name, fixture.direction, fromHex(fixture.hex)).outcome;
const classOf = (outcome: object) => Object.keys(outcome)[0];

/**
 * What a fixture holds this codec to, as a view of an outcome, or nothing. Of an older version's,
 * only what was valid is held to, and only its type and binary fields: a newer build may add
 * fields to what it re-encodes, and read what an older one skipped or refused. Of the current
 * version's, every outcome is held to: what is valid exactly, as a value, what is skipped exactly,
 * and what is refused as refused, in words of this codec's own.
 */
function frameView(fixture: FrameFixture, current: boolean) {
  const recorded = fixture.outcome;
  if (current) {
    return "malformed" in recorded ? classOf : (outcome: FrameOutcome) => outcome;
  }
  return "canonical" in recorded
    ? (outcome: FrameOutcome) => ("canonical" in outcome ? outcome.canonical.head : outcome)
    : undefined;
}

/** What a spawn spec fixture holds this codec to, as `frameView` says of a frame. */
function specView(fixture: SpawnSpecFixture, current: boolean) {
  const canonical = "canonical" in fixture.outcome;
  if (current) return canonical ? (outcome: SpawnSpecOutcome) => outcome : classOf;
  return canonical ? classOf : undefined;
}

/** Each frame of `version` this codec is held to, with its label and its view. */
const heldFrames = (version: string) =>
  frames(version).flatMap((fixture) => {
    const view = frameView(fixture, version === HOLDER_PROTOCOL_VERSION);
    return view === undefined ? [] : [[label(fixture), fixture, view] as const];
  });

const heldSpecs = (version: string) =>
  specs(version).flatMap((fixture) => {
    const view = specView(fixture, version === HOLDER_PROTOCOL_VERSION);
    return view === undefined ? [] : [[fixture.name, fixture, view] as const];
  });

const codesOf = (direction: string) =>
  [
    ...new Set(
      frames(HOLDER_PROTOCOL_VERSION).flatMap((fixture) =>
        fixture.direction === direction && "canonical" in fixture.outcome
          ? [Number.parseInt(fixture.outcome.canonical.head.slice(0, 2), 16)]
          : [],
      ),
    ),
  ].toSorted((a, b) => a - b);
const sorted = (codes: Record<string, number>) => Object.values(codes).toSorted((a, b) => a - b);
const errorCodes = () =>
  frames(HOLDER_PROTOCOL_VERSION).flatMap((fixture) => {
    const json = "canonical" in fixture.outcome ? fixture.outcome.canonical.json : undefined;
    const error = HolderError.safeParse(json);
    return fixture.direction === "reply" && error.success ? [error.data.code] : [];
  });

describe("holder fixtures", () => {
  it("are kept for the current version", () => {
    expect(versions).toContain(HOLDER_PROTOCOL_VERSION);
  });

  // Every version this build has fixtures of, its own included, each through this codec.
  describe.each(versions)("of %s", (version) => {
    it.each(heldFrames(version))("decode %s as this codec must", (_, fixture, view) => {
      expect(view(outcomeOf(fixture))).toEqual(view(fixture.outcome));
    });

    it.each(heldSpecs(version))("read the spawn spec %s as this codec must", (_, fixture, view) => {
      expect(view(readSpawnSpec(fixture.json))).toEqual(view(fixture.outcome));
    });

    it("negotiate as recorded", () => {
      const agreed = negotiations(version).map(({ ours, theirs }) => negotiateHolder(ours, theirs));
      expect(agreed).toEqual(negotiations(version).map((n) => n.agreed));
    });
  });

  describe("of the current version", () => {
    it("hold every request and reply type, valid", () => {
      expect([codesOf("request"), codesOf("reply")]).toEqual([
        sorted(HOLDER_REQUEST_CODES),
        sorted(HOLDER_REPLY_CODES),
      ]);
    });

    it("hold every error code", () => {
      expect(errorCodes()).toEqual(expect.arrayContaining([...HOLDER_ERROR_CODES]));
    });

    it("name the limits and codes this codec keeps", () => {
      expect(read(HOLDER_PROTOCOL_VERSION, "constants.json")).toEqual({
        HOLDER_PROTOCOL_VERSION,
        HOLDER_VERSION_MAX_BYTES,
        HOLDER_TAG_NAME_MAX_BYTES,
        HOLDER_TAG_VALUE_MAX_BYTES,
        HOLDER_RESERVED_TAG_NAMES,
        HOLDER_RESERVED_ENV_NAMES,
        HOLDER_MAX_COLS,
        HOLDER_MAX_ROWS,
        HOLDER_MAX_HISTORY_LINES,
        HOLDER_DEFAULT_HISTORY_LINES: HolderSpawnSpec.shape.historyLines.parse(undefined),
        HOLDER_MAX_REQUEST_BYTES,
        HOLDER_MAX_REPLY_BYTES,
        HOLDER_REQUEST_CODES,
        HOLDER_REPLY_CODES,
        HOLDER_ERROR_CODES,
        HOLDER_THEME_COLOURS: TERMINAL_COLOURS,
      });
    });
  });
});

describe("the protocol id", () => {
  it("is what a client in another language gets hashing the committed schema directory", async () => {
    const dir = fileURLToPath(new URL("../packages/protocol/schema/", import.meta.url));
    const hash = createHash("sha256");
    for (const name of readdirSync(dir)
      .filter((n) => n.endsWith(".json"))
      .toSorted()) {
      hash
        .update(name)
        .update("\0")
        .update(readFileSync(join(dir, name)))
        .update("\0");
    }
    expect(await protocolId()).toBe(hash.digest("hex"));
  });

  it("counts the constants the TypeScript daemon runs with, as the Rust protocol names them", () => {
    const semantics = new URL("../packages/protocol/schema/semantics.json", import.meta.url);
    expect(JSON.parse(readFileSync(semantics, "utf8"))).toMatchObject({
      constants: { HISTORY_LINES, STREAM_FRAME_MAX_BYTES, EVENT_FRAME_MAX_BYTES },
    });
  });
});
