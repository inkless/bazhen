import type { ShellFolderRow, ShellLineRow } from "./folders.ts";

/** The clock the fixtures' times are counted to. */
export const NOW = Date.parse("2026-12-20T10:05:00Z");

/** `seconds` before `NOW`, as the protocol writes a time. */
export const ago = (seconds: number) => new Date(NOW - seconds * 1000).toISOString();

/** A standalone shell at its prompt, or what `over` makes of it. */
export const shellRow = (id: string, over: Partial<ShellLineRow> = {}): ShellLineRow => ({
  id,
  state: "running",
  linkedAgentId: null,
  label: "larkspur",
  busy: false,
  cwd: "/home/dev/src/larkspur",
  openedAt: ago(3000),
  creatingSince: null,
  started: true,
  givenUp: false,
  needsRestart: false,
  retypeable: false,
  ...over,
});

/** The folders of `shells`, in the order they come, as the view groups them. */
export function foldersOf(shells: readonly ShellLineRow[]): ShellFolderRow[] {
  const byPath = new Map<string, string[]>();
  for (const { cwd, id } of shells) byPath.set(cwd, [...(byPath.get(cwd) ?? []), id]);
  return [...byPath.values()].map((shellIds, i) => ({ id: `dir_${i}`, shellIds }));
}
