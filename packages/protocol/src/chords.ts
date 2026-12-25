import { z } from "zod";
import cases from "../fixtures/keys/chords.json" with { type: "json" };

/** A chord as config.toml could write it, and what each table makes of it: null for refused. */
export interface ChordCase {
  readonly chord: string;
  readonly terminal: string | null;
  readonly app: string | null;
}

/**
 * The chord cases the daemon's grammar and each app's are held to alike. A function, so a bundle
 * that never calls it leaves the cases out.
 */
export function chordCases(): readonly ChordCase[] {
  const shape = z.object({
    chord: z.string(),
    terminal: z.string().nullable(),
    app: z.string().nullable(),
  });
  return z.array(shape).parse(cases);
}
