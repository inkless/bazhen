import type { TryApproverResponse } from "../../subjects/needs-you.ts";

const WHEN: Intl.DateTimeFormatOptions = { dateStyle: "medium", timeStyle: "short" };

/** `at` in the browser's own language and time zone. */
export const when = (at: string) => new Intl.DateTimeFormat(undefined, WHEN).format(new Date(at));

/** How a try ended. */
export function tried({ exitCode, problem }: TryApproverResponse): string {
  if (problem !== null) return `The try failed: ${problem}.`;
  return exitCode === 0 ? "It ran and ended well." : `It ran and ended with exit code ${exitCode}.`;
}

export const messageOf = (error: unknown) =>
  error instanceof Error ? error.message : String(error);
