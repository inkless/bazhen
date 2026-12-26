import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname } from "node:path";
import { DEFAULT_ORIGIN, originAt } from "./address.ts";

/** The origin kept in `file`, or Bazhen's own where the file is missing or holds no such thing. */
export function readAddress(file: string): string {
  let kept: unknown;
  try {
    kept = JSON.parse(readFileSync(file, "utf8"));
  } catch {
    return DEFAULT_ORIGIN;
  }
  const origin = typeof kept === "object" && kept !== null && "origin" in kept ? kept.origin : null;
  return (typeof origin === "string" ? originAt(origin) : null) ?? DEFAULT_ORIGIN;
}

/** Keeps `origin` in `file` for the next start. */
export function writeAddress(file: string, origin: string): void {
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, `${JSON.stringify({ origin })}\n`);
}
