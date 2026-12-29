// Whether a built daemon carries the very page that was checked:
// `node scripts/page-in-program.ts <program> <sha256>`, with the hash page-check.ts said. While
// cargo builds, the page lies in a file, which something may change after the check.
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { isMain } from "./is-main.ts";
import { packsIn } from "./page-pack.ts";

/** Why `program` isn't one with the page of the hash `checked`, and no other. */
export function pageInFailure(program: Buffer, checked: string): string | undefined {
  const [pack, ...more] = packsIn(program);
  if (pack === undefined || more.length > 0) {
    return `it holds ${packsIn(program).length} pages, not one`;
  }
  const held = createHash("sha256").update(pack).digest("hex");
  return held === checked ? undefined : `its page is ${held}, and the one checked was ${checked}`;
}

if (isMain(import.meta)) {
  const [program, checked, ...more] = process.argv.slice(2);
  if (program === undefined || checked === undefined || more.length > 0) {
    console.error("usage: node scripts/page-in-program.ts <program> <sha256>");
    process.exit(2);
  }
  const failure = pageInFailure(readFileSync(program), checked);
  if (failure !== undefined) {
    console.error(`${program} can't be released: ${failure}`);
    process.exit(1);
  }
}
