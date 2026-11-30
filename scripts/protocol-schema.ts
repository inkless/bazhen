// Writes the fixtures the TypeScript code records for other languages into
// packages/protocol/fixtures/: the API messages', which hold other languages' types to these, and
// what the TypeScript code makes of config, core machines, agent events, numbers, details and
// Codex.
// With `--check`, writes nothing and fails when the committed files differ from a fresh export, so
// a protocol change can't ship without them. Only files git tracks count as committed: a generated
// file left unstaged would pass here and fail in CI. The protocol's JSON Schema,
// packages/protocol/schema/, and the id it hashes to, and the holder protocol's and role files'
// fixtures, are `cargo xtask schema`'s, from the Rust crates. Nothing here writes or checks
// packages/protocol/fixtures/store/: it is the TypeScript daemon's store as it was when the Rust
// daemon took over, a golden the Rust store's tests read, and a migration after it is tested in Rust.

import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { apiFixtures } from "../packages/protocol/src/api-fixtures.ts";
import { configFixture } from "../apps/daemon/src/config/fixture.ts";
import { agentEventFixture } from "./agent-event-fixtures.ts";
import { codexFixture } from "./codex-fixtures.ts";
import { coreFixture } from "./core-fixtures.ts";
import { detailFixture } from "./detail-fixtures.ts";
import { numberFixture } from "./number-fixtures.ts";
import { isMain } from "./is-main.ts";

/** The files that are missing, stale or extra in `actual`, compared with `expected`. */
export function drift(
  expected: Readonly<Record<string, string>>,
  actual: Readonly<Record<string, string>>,
): string[] {
  const names = new Set([...Object.keys(expected), ...Object.keys(actual)]);
  return [...names].filter((name) => expected[name] !== actual[name]).toSorted();
}

const root = fileURLToPath(new URL("../packages/protocol/", import.meta.url));

/** Each generated directory, relative to the package, with the files it should hold. */
const outputs = async (): Promise<Record<string, Record<string, string>>> => ({
  "fixtures/api/": apiFixtures(),
  "fixtures/config/": configFixture(),
  "fixtures/core/": coreFixture(),
  "fixtures/agents/": agentEventFixture(),
  "fixtures/numbers/": numberFixture(),
  "fixtures/details/": detailFixture(),
  "fixtures/codex/": await codexFixture(),
});

function committed(dir: string): Record<string, string> {
  if (!existsSync(dir)) return {};
  const tracked = execFileSync("git", ["ls-files", "--", "*.json"], { cwd: dir, encoding: "utf8" });
  return Object.fromEntries(
    tracked
      .split("\n")
      .filter(Boolean)
      .map((name) => [name, readFileSync(join(dir, name), "utf8")]),
  );
}

if (isMain(import.meta)) {
  const check = process.argv.includes("--check");
  let failed = false;
  for (const [relative, expected] of Object.entries(await outputs())) {
    const dir = join(root, relative);
    const stale = drift(expected, committed(dir));
    if (check) {
      if (stale.length > 0) {
        console.error(
          `packages/protocol/${relative} is stale (${stale.join(", ")}): run \`make schema\` and commit the result.`,
        );
        failed = true;
      }
      continue;
    }
    mkdirSync(dir, { recursive: true });
    for (const name of stale) {
      const content = expected[name];
      if (content === undefined) rmSync(join(dir, name));
      else writeFileSync(join(dir, name), content);
    }
  }
  if (failed) process.exit(1);
}
