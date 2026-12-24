import type { ProgramChangeRow, ProgramOffer, ProgramRow } from "./programs.ts";
import { wireId } from "./subjects.fixture.ts";

const DEVICE = {
  deviceId: wireId("dev", 1),
  deviceName: "Phone",
  devicePairedAt: "2026-12-20T10:00:00.000Z",
};

export const CONFIRMATION = { at: "2026-12-23T10:00:00.000Z", ...DEVICE };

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

/** The list of who is asked. */
export const listRow = (more: Partial<ProgramRow> = {}): ProgramRow =>
  programRow({
    id: "answers.toml",
    file: "~/.config/bazhen/answers.toml",
    timeLimitSeconds: null,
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
  means: null,
});

/** A list of who is asked, whose `text` means what `means` says. */
export const listText = (text: string, means: string) => ({
  file: "~/.config/bazhen/answers.toml",
  timeLimitSeconds: 0,
  text,
  means,
});

export const programOffer = (more: Partial<ProgramOffer> = {}): ProgramOffer => ({
  name: "notify",
  digest: "a".repeat(64),
  now: programText('#!/bin/sh\nnotify-send "$1"\n'),
  confirmed: null,
  altered: false,
  ...more,
});

/** Who is asked with no list confirmed. */
export const ASKED = "You are asked. After 30 minutes the answer is no.";

/** The view of `programs`, as the daemon serves it. */
export const programsBody = (
  programs: readonly ProgramRow[],
  changes: readonly ProgramChangeRow[] = [],
  {
    problem = null,
    mayAct = true,
    asked = null,
  }: { problem?: string | null; mayAct?: boolean; asked?: string | null } = {},
) => ({
  fields: { problem, mayAct, asked, askedFile: "~/.config/bazhen/answers.toml" },
  lists: { programs: programs.map((row) => ({ ...row })), changes: changes.map((c) => ({ ...c })) },
});

/** What the client throws when the daemon refuses with `code`. */
export const refused = (code: string, message: string) =>
  Object.assign(new Error(message), { problem: { code, message, retryable: false } });
