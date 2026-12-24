import { describe, expect, it } from "vitest";
import type { ProgramRow } from "../../subjects/programs.ts";
import { covered, standing, tried } from "./program-words.ts";

const CONFIRMATION = {
  at: "2026-12-23T10:00:00.000Z",
  deviceId: "dev_0",
  deviceName: "Phone",
  devicePairedAt: "2026-12-20T10:00:00.000Z",
};

const row = (more: Partial<ProgramRow>): ProgramRow => ({
  id: "notify",
  state: "unconfirmed",
  changed: [],
  problem: null,
  file: "~/alert.sh",
  timeLimitSeconds: 10,
  confirmation: null,
  altered: false,
  ...more,
});

const PATH =
  "You confirm only this script. python3, which runs it, is found through PATH and can change without Bazhen asking you again.";

describe("covered", () => {
  it.each([
    ["#!/usr/bin/env python3\nprint()", PATH],
    ["#! /usr/bin/env -S LANG=C python3 -u\n", PATH],
    [
      "#!/bin/sh\n",
      "You confirm only this script. /bin/sh, which runs it, can change without Bazhen asking you again.",
    ],
    [
      "#!/usr/bin/env /opt/py\n",
      "You confirm only this script. /opt/py, which runs it, can change without Bazhen asking you again.",
    ],
  ])("names what runs %j, and says how it is found", (text, said) => {
    expect(covered(text)).toBe(said);
  });
});

const change = (...changed: ProgramRow["changed"]) =>
  standing(row({ state: "changed", changed, confirmation: CONFIRMATION }));

const list = (more: Partial<ProgramRow>) => standing(row({ id: "answers.toml", ...more }));

describe("standing", () => {
  it("says of the list whether what was confirmed holds, and never that it runs", () => {
    const held = { confirmation: CONFIRMATION };
    expect([
      list({}),
      list({ state: "changed", ...held }),
      list({ state: "unusable", problem: "permissions.ask: it asks nobody", ...held }),
      list({ state: "unusable", problem: "permissions.ask: it asks nobody" }),
      list({ state: "unnamed", ...held }),
      list({ state: "stopped" }),
      list({ state: "confirmed", altered: true, ...held }),
    ]).toEqual([
      {
        said: "Waiting for you. It changes nothing until you confirm it.",
        read: "Read and confirm",
        runs: false,
      },
      {
        said: "It changed since you confirmed it. What you confirmed still holds.",
        read: "Read the change",
        runs: false,
      },
      {
        said: "Can't be used: permissions.ask: it asks nobody. What you confirmed still holds.",
        read: null,
        runs: false,
      },
      {
        said: "Can't be used: permissions.ask: it asks nobody.",
        read: null,
        runs: false,
      },
      {
        said: "The file is gone. What you confirmed still holds, until you use the default.",
        read: null,
        runs: false,
      },
      {
        said: "The default is used. The file changes nothing until you confirm it again.",
        read: "Read and confirm",
        runs: false,
      },
      {
        said: "What you confirmed was changed in Bazhen's database. It doesn't hold until you confirm it again.",
        read: "Read and confirm",
        runs: false,
      },
    ]);
  });

  it("says a new or stopped program doesn't run, and offers to confirm it alone", () => {
    expect([standing(row({})), standing(row({ state: "stopped" }))]).toEqual([
      {
        said: "Waiting for you. It doesn't run until you confirm it.",
        read: "Read and confirm",
        runs: false,
      },
      {
        said: "Stopped. It doesn't run until you confirm it again.",
        read: "Read and confirm",
        runs: false,
      },
    ]);
  });

  it("says what changed of a program, and that it still runs as it was confirmed", () => {
    expect([
      change("text"),
      change("path", "time_limit").said,
      change("text", "path", "time_limit").said,
    ]).toEqual([
      {
        said: "Its text changed since you confirmed it. What you confirmed still runs.",
        read: "Read the change",
        runs: true,
      },
      "Its path and time limit changed since you confirmed it. What you confirmed still runs.",
      "Its text, path and time limit changed since you confirmed it. What you confirmed still runs.",
    ]);
  });

  it("says why a program can't be confirmed, and whether an earlier one runs", () => {
    const broken = { state: "unusable", problem: "it isn't UTF-8 text" } as const;
    expect([
      standing(row(broken)),
      standing(row({ ...broken, confirmation: CONFIRMATION })),
    ]).toEqual([
      { said: "Can't be confirmed: it isn't UTF-8 text.", read: null, runs: false },
      {
        said: "Can't be confirmed: it isn't UTF-8 text. What you confirmed still runs.",
        read: null,
        runs: true,
      },
    ]);
  });

  it("says a program config.toml no longer names can run until it is stopped", () => {
    expect(standing(row({ state: "unnamed", confirmation: CONFIRMATION }))).toEqual({
      said: "No longer named in config.toml. What you confirmed can still run, also if it's named again, until you stop it.",
      read: null,
      runs: true,
    });
  });

  it("says a program whose confirmed text was altered doesn't run, and what makes it run again", () => {
    const altered = { confirmation: CONFIRMATION, altered: true };
    const again = {
      said: "What you confirmed was changed in Bazhen's database. It doesn't run until you confirm it again.",
      read: "Read and confirm",
      runs: false,
    };
    expect([
      standing(row({ ...altered, state: "confirmed" })),
      standing(row({ ...altered, state: "changed", changed: ["text"] })),
      standing(row({ ...altered, state: "unusable", problem: "it isn't UTF-8 text" })),
      standing(row({ ...altered, state: "unnamed" })),
    ]).toEqual([
      again,
      again,
      { said: "Can't be confirmed: it isn't UTF-8 text.", read: null, runs: false },
      {
        said: "No longer named in config.toml. What you confirmed was changed in Bazhen's database, so it doesn't run.",
        read: null,
        runs: false,
      },
    ]);
  });

  it("says which device confirmed a program", () => {
    const { said, read, runs } = standing(row({ state: "confirmed", confirmation: CONFIRMATION }));
    expect([said.startsWith("Confirmed on Phone, "), said.includes("2026"), read, runs]).toEqual([
      true,
      true,
      "Read",
      true,
    ]);
  });
});

describe("tried", () => {
  it("says how a try ended", () => {
    const ran = { exitCode: 0, problem: null, stdout: "", stderr: "" };
    expect([
      tried(ran),
      tried({ ...ran, exitCode: 3 }),
      tried({ ...ran, exitCode: null, problem: "a signal ended it" }),
    ]).toEqual([
      "It ran and ended well.",
      "It ran and ended with exit code 3.",
      "The try failed: a signal ended it.",
    ]);
  });
});
