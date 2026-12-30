import { CONFIRMATION } from "./plugins.fixture.ts";
import type { ProgramChangeRow, ProgramOffer, ProgramRow } from "./programs.ts";

export const programRow = (more: Partial<ProgramRow> = {}): ProgramRow => ({
  id: "notify",
  state: "unconfirmed",
  changed: [],
  problem: null,
  file: "~/bin/notify",
  timeLimitSeconds: 10,
  confirmation: null,
  altered: false,
  ...more,
});

export const changeRow = (more: Partial<ProgramChangeRow> = {}): ProgramChangeRow => ({
  id: "1",
  name: "notify",
  stopped: false,
  file: "~/bin/notify",
  ...CONFIRMATION,
  ...more,
});

export const programText = (text: string) => ({
  file: "~/bin/notify",
  timeLimitSeconds: 10,
  text,
});

export const programOffer = (more: Partial<ProgramOffer> = {}): ProgramOffer => ({
  name: "notify",
  digest: "a".repeat(64),
  now: programText('#!/bin/sh\nnotify-send "$1"\n'),
  confirmed: null,
  altered: false,
  ...more,
});

/** The view of `programs`, as the daemon serves it. */
export const programsBody = (
  programs: readonly ProgramRow[],
  changes: readonly ProgramChangeRow[] = [],
  { problem = null }: { problem?: string | null } = {},
) => ({
  fields: { problem, approverFile: "~/.config/bazhen/prompts/approver.md" },
  lists: { programs: programs.map((row) => ({ ...row })), changes: changes.map((c) => ({ ...c })) },
});
