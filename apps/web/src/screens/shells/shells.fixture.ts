import type { ShellListRow, ShellRow, ViewBody } from "@bazhen/protocol/web";
import type { ShellFolderRow, ShellLineRow } from "./folders.ts";
import type { OpenShell } from "./notice.ts";
import type { ShellDetailsProps } from "./ShellDetails.tsx";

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

/** A standalone shell at its prompt as the open shell reads it, or what `over` makes of it. */
export const openShell = (over: Partial<OpenShell> = {}): OpenShell => ({
  id: "term_story",
  generation: 1,
  theme: "dark",
  label: "larkspur",
  cwd: "/home/dev/src/larkspur",
  linkedAgentId: null,
  state: "running",
  busy: false,
  openedAt: ago(3000),
  creatingSince: null,
  started: true,
  givenUp: false,
  givesUpAt: null,
  needsRestart: null,
  retypeable: false,
  failure: null,
  ...over,
});

/** A standalone shell at its prompt as Details reads it, or what `over` makes of it. */
export const shellDetails = (
  over: Partial<ShellDetailsProps["shell"]> = {},
): ShellDetailsProps["shell"] => ({
  label: "larkspur",
  name: null,
  state: "running",
  program: null,
  cwd: "/home/dev/src/larkspur",
  currentCwd: "/home/dev/src/larkspur",
  openedAt: ago(10_800),
  attachCommand: null,
  agent: null,
  ...over,
});

/** The folders of `shells`, in the order they come, as the view groups them. */
export function foldersOf(shells: readonly Pick<ShellLineRow, "id" | "cwd">[]): ShellFolderRow[] {
  const byPath = new Map<string, string[]>();
  for (const { cwd, id } of shells) byPath.set(cwd, [...(byPath.get(cwd) ?? []), id]);
  return [...byPath.values()].map((shellIds, i) => ({ id: `dir_${i}`, shellIds }));
}

/** An id of `kind` as the daemon writes one, the same for the same `n`. */
export const wireId = (kind: string, n: number) =>
  `${kind}_${"0".repeat(12)}7${"0".repeat(3)}8${String(n).padStart(15, "0")}`;

/** The shells view's row of a standalone shell at its prompt, or what `over` makes of it. */
export const wireShell = (n: number, over: Partial<ShellListRow> = {}): ShellListRow => ({
  ...shellRow(wireId("term", n)),
  creatingSince: null,
  currentCwd: null,
  environmentId: wireId("env", 1),
  generation: 3,
  name: null,
  ...over,
});

/** A body of the shells view with `rows`, one of which another build may have written. */
export const shellsBody = (
  rows: readonly (Omit<ShellListRow, "state"> & { state: string })[],
  shellCount = rows.length,
): ViewBody => ({
  fields: { shellCount },
  lists: { folders: foldersOf(rows).map((f) => ({ ...f, label: "folder" })), shells: [...rows] },
});

/** The body of the view of one shell at its prompt, or of what `over` makes of it. */
export const shellBody = (n: number, over: Partial<ShellRow> = {}): ViewBody => ({
  fields: {},
  lists: {
    shell: [
      {
        ...openShell(),
        linkedAgentLabel: null,
        id: wireId("term", n),
        attachCommand: null,
        commands: [],
        creatingSince: undefined,
        currentCwd: null,
        environmentId: wireId("env", 1),
        foreground: null,
        generation: 3,
        lastCommand: null,
        name: null,
        ...over,
      } satisfies ShellRow,
    ],
  },
});

/** The body of the view of the folders used last. */
export const usedBody = (folders: readonly string[]): ViewBody => ({
  fields: { folderCount: folders.length, tooLongCount: 0 },
  lists: { folders: folders.map((folder) => ({ id: folder, folder, usedAt: ago(60) })) },
});

/** What a read of the view of one failed shell answers, or of what `over` makes of it. */
export const shellRead = (over: Partial<ShellRow> = {}) => ({
  at: 1,
  body: shellBody(1, { state: "failed", started: false, ...over }),
});
