import { ShellName } from "@bazhen/protocol/web";
import type { Checked } from "../rename/Rename.tsx";

/** The name typed for a shell: none takes its name away. */
export function checkShellName(typed: string): Checked<string | null> {
  if (typed === "") return { name: null };
  const read = ShellName.safeParse(typed);
  if (read.success) return { name: read.data };
  return {
    problem:
      "A name is at most 80 characters, with no control characters or text-direction overrides.",
  };
}
