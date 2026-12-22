import { describe, expect, it } from "vitest";
import { z } from "zod";
import * as generated from "./gen/protocol.ts";

declare global {
  interface ImportMeta {
    /** Vite's, which vitest runs: the text of each file a pattern matches, by its path. */
    glob(
      pattern: string | readonly string[],
      options: { query: "?raw"; import: "default"; eager: true },
    ): Record<string, unknown>;
  }
}

/**
 * The text of each API fixture, the core's and the work layer's views', by its file's name, as
 * `cargo xtask schema` writes it, which its `--check` holds the committed folders to. Imported as
 * text, which keeps a lone surrogate's escape that a JSON module refuses.
 */
const files = new Map(
  Object.entries(
    import.meta.glob(["../fixtures/api/*.json", "../fixtures/work/*.json"], {
      query: "?raw",
      import: "default",
      eager: true,
    }),
  ).map(([path, text]) => [path.slice(path.lastIndexOf("/") + 1), z.string().parse(text)]),
);

/** Each message the fixtures hold, by its file's name. `checks.json` holds no message. */
const messages = [...files.keys()]
  .filter((file) => file !== "checks.json")
  .map((file) => file.slice(0, -".json".length));

/** `value` with every lone surrogate in its strings made U+FFFD, as UTF-8 can hold it. */
function wellFormed(value: unknown): unknown {
  if (typeof value === "string") return value.toWellFormed();
  if (Array.isArray(value)) return value.map(wellFormed);
  if (typeof value === "object" && value !== null) {
    return Object.fromEntries(Object.entries(value).map(([k, v]) => [k, wellFormed(v)]));
  }
  return value;
}

/**
 * A fixture file: each example of its message, what was sent and what the protocol reads it as,
 * each lone surrogate in its text made U+FFFD, as the writer holds it.
 */
const Fixture = z
  .array(z.object({ name: z.string(), wire: z.unknown(), parsed: z.unknown() }))
  .min(1);

const schemas = new Map<string, unknown>(Object.entries(generated));

/** The generated schema of a message, or none. */
function schemaOf(message: string): z.ZodType | undefined {
  const schema = schemas.get(message);
  return schema instanceof z.ZodType ? schema : undefined;
}

/** A message's committed examples. */
function examplesOf(message: string) {
  const text = files.get(`${message}.json`) ?? "[]";
  return Fixture.parse(JSON.parse(text)).map((example) => ({ message, ...example }));
}

/** What the generated schema makes of an example, beside what the protocol made of it. */
function reading(example: ReturnType<typeof examplesOf>[number]) {
  const read = schemaOf(example.message)?.safeParse(example.wire);
  const at = { message: example.message, example: example.name };
  return {
    read: { ...at, value: wellFormed(read?.data), issues: read?.error?.issues ?? [] },
    expected: { ...at, value: example.parsed, issues: [] },
  };
}

const examples = messages.flatMap(examplesOf);

/** Where `cargo xtask schema` writes the planted corpus, which `make check` runs (its rust-schema-check step). */
const CORPUS = new URL("../../../target/protocol-shadow/corpus.json", import.meta.url);

/**
 * A planted case: a fixture example of a message broken or stretched at one field, and whether the
 * Rust protocol's schema takes it, as the keyword it was planted by says.
 */
const Case = z.object({
  schema: z.string(),
  path: z.string(),
  kind: z.string(),
  body: z.string(),
  expect: z.enum(["accept", "refuse"]),
});
type Case = z.infer<typeof Case>;

/** corpus.json, as a JSON module, or why it won't load. */
async function corpus(): Promise<Case[]> {
  try {
    const loaded: unknown = await import(CORPUS.href, { with: { type: "json" } });
    return z.object({ default: z.array(Case).min(1) }).parse(loaded).default;
  } catch (error) {
    throw new Error(`${CORPUS.pathname} won't load: run \`scripts/xtask.sh xtask schema\``, {
      cause: error,
    });
  }
}

/** Where the generated schema judges a case otherwise than its keyword says, or has no schema. */
function misjudged(c: Case): string[] {
  const schema = schemaOf(c.schema);
  if (schema === undefined) return [`${c.schema}: no generated schema`];
  const takes = schema.safeParse(JSON.parse(c.body)).success;
  return takes === (c.expect === "accept")
    ? []
    : [`${c.schema}${c.path} (${c.kind}): ${takes ? "takes" : "refuses"} ${c.body}`];
}

const cases = await corpus();

/** A check's verdict on an input, as checks.json holds it. */
const Verdict = z.object({
  input: z.string(),
  ok: z.boolean(),
  value: z.unknown().optional(),
  message: z.string().optional(),
});

/** The verdicts of the checks the generated schemas make, as the Rust protocol gives them. */
const Checks = z.object({
  agentName: z.array(Verdict).min(1),
  agentRef: z.array(Verdict).min(1),
  role: z.array(Verdict).min(1),
  modelName: z.array(Verdict).min(1),
  pastSessionId: z.array(Verdict).min(1),
  offerToken: z.array(Verdict).min(1),
  protocolVersion: z.array(Verdict).min(1),
  taskNoteText: z.array(Verdict).min(1),
  datetime: z.array(z.object({ input: z.string(), ok: z.boolean(), ms: z.number().optional() })),
});

const checks = Checks.parse(JSON.parse(files.get("checks.json") ?? "{}"));

/**
 * What `schema` makes of each input of `verdicts`, as a verdict, its message, each issue's joined,
 * only when given.
 */
function judged(schema: z.ZodType, verdicts: readonly z.infer<typeof Verdict>[]) {
  return verdicts.map(({ input, message }) => {
    const read = schema.safeParse(input);
    if (read.success) return { input, ok: true, value: read.data };
    return message === undefined
      ? { input, ok: false }
      : { input, ok: false, message: read.error.issues.map((i) => i.message).join("; ") };
  });
}

/** What the generated schema makes of each input of `verdicts`, and when each is, in ms. */
function timed(verdicts: readonly { input: string }[]) {
  return verdicts.map(({ input }) =>
    generated.Timestamp.safeParse(input).success
      ? { input, ok: true, ms: Date.parse(input) }
      : { input, ok: false },
  );
}

describe("the zod the Rust protocol writes", () => {
  it("has a schema for each message the protocol's fixtures hold", () => {
    expect(messages.length).toBeGreaterThan(0);
    expect(messages.filter((message) => schemaOf(message) === undefined)).toEqual([]);
  });

  it("reads each fixture's example as the protocol reads it", () => {
    expect(examples.length).toBeGreaterThan(messages.length);
    const readings = examples.map(reading);
    expect(readings.map((r) => r.read)).toEqual(readings.map((r) => r.expected));
  });

  it("gives each check's verdict the Rust protocol's fixtures hold", () => {
    const read = {
      agentName: judged(generated.AgentName, checks.agentName),
      agentRef: judged(generated.AgentRef, checks.agentRef),
      role: judged(generated.Role, checks.role),
      modelName: judged(generated.ModelName, checks.modelName),
      pastSessionId: judged(generated.PastSessionId, checks.pastSessionId),
      offerToken: judged(generated.OfferToken, checks.offerToken),
      protocolVersion: judged(generated.ProtocolVersion, checks.protocolVersion),
      taskNoteText: judged(generated.TaskNoteText, checks.taskNoteText),
      datetime: timed(checks.datetime),
    };
    expect(read).toEqual(checks);
  });

  it("judges each planted case as the Rust protocol's schema says", () => {
    expect(new Set(cases.map((c) => c.expect))).toEqual(new Set(["accept", "refuse"]));
    expect(cases.flatMap(misjudged)).toEqual([]);
  });
});
