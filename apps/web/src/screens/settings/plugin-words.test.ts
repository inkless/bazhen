import { describe, expect, it } from "vitest";
import type { PluginRow } from "../../subjects/plugins.ts";
import {
  confirmedPlugin,
  pluginContents,
  pluginFile,
  pluginRow,
} from "../../subjects/plugins.fixture.ts";
import {
  fileNote,
  filesSaid,
  filesToRead,
  leftOut,
  partSaid,
  pluginStanding,
} from "./plugin-words.ts";
import { when } from "./program-words.ts";

const OLD_API = "its plugin.toml is for api 0.1 and this Bazhen takes 0.2: see bazhen docs plugins";
const ALTERED = "Bazhen's record of what you confirmed was changed. Read it and confirm it again";

describe("pluginStanding", () => {
  it.each<[string, PluginRow, string, string | null]>([
    [
      "waits",
      pluginRow(),
      "Waiting for you. It doesn't run until you confirm it.",
      "Read and confirm",
    ],
    [
      "is confirmed",
      confirmedPlugin(),
      `Confirmed on Phone, ${when("2026-12-23T10:00:00.000Z")}.`,
      "Read",
    ],
    [
      "changed",
      confirmedPlugin({ state: "changed", changed: ["files", "folder", "leads_to", "pages"] }),
      "Its files, folder, place its folder leads to and pages changed since you confirmed it. What you confirmed still runs.",
      "Read the change",
    ],
    [
      "is gone",
      confirmedPlugin({ state: "missing", problem: "there is no plugins/tickets" }),
      "Its folder is gone: there is no plugins/tickets. What you confirmed still runs.",
      null,
    ],
    [
      "has a mistake and was never confirmed",
      pluginRow({ state: "unusable", problem: "it has no plugin.toml", title: null }),
      "Can't be confirmed: it has no plugin.toml.",
      null,
    ],
    [
      "has a mistake since it was confirmed",
      confirmedPlugin({ state: "unusable", problem: "links.sh is a link" }),
      "Can't be confirmed: links.sh is a link. What you confirmed still runs.",
      null,
    ],
    [
      "is stopped",
      pluginRow({ state: "stopped" }),
      "Stopped. It doesn't run until you confirm it again.",
      "Read and confirm",
    ],
    [
      "is stopped and has a mistake",
      pluginRow({ state: "stopped", problem: "it has no title" }),
      "Stopped. It doesn't run until you confirm it again. It can't be confirmed as it is: it has no title.",
      null,
    ],
    [
      "is for an api that is no longer taken",
      confirmedPlugin({ state: "unusable", title: null, problem: OLD_API, wontRun: OLD_API }),
      "Doesn't run, and can't be confirmed. Its plugin.toml is for api 0.1 and this Bazhen takes 0.2: see bazhen docs plugins.",
      null,
    ],
    [
      "was changed in the database and has a mistake",
      confirmedPlugin({ state: "unusable", problem: "it has no title", wontRun: ALTERED }),
      `Can't be confirmed: it has no title. It doesn't run, as ${ALTERED}.`,
      null,
    ],
    [
      "is for an api that is no longer taken, and was mended in its folder",
      confirmedPlugin({ state: "changed", changed: ["files"], title: null, wontRun: OLD_API }),
      `Its files changed since you confirmed it. What you confirmed doesn't run, as ${OLD_API}.`,
      "Read the change",
    ],
    [
      "has another mistake that also keeps it from running",
      confirmedPlugin({
        state: "unusable",
        problem: "plugin.toml: it has no title",
        wontRun: "it has no title",
      }),
      "Doesn't run, and can't be confirmed. It has no title.",
      null,
    ],
    [
      "was changed in the database",
      confirmedPlugin({ wontRun: ALTERED }),
      `It doesn't run, as ${ALTERED}.`,
      "Read and confirm",
    ],
    [
      "was changed in the database and in its folder",
      confirmedPlugin({ state: "changed", wontRun: ALTERED }),
      `It changed since you confirmed it. It doesn't run, as ${ALTERED}.`,
      "Read and confirm",
    ],
  ])("of one that %s", (_, row, said, read) => {
    expect(pluginStanding(row)).toEqual({ said, read });
  });
});

describe("partSaid", () => {
  it("says what each part is for, what it runs and for how long, and names one it doesn't know", () => {
    const said = ["links", "alerts", "page", "constructor"].map((name) =>
      partSaid({ name, run: "a.sh", timeLimitSeconds: 1 }),
    );
    expect(said).toEqual([
      "Labels links: runs a.sh, for up to 1 second.",
      "Sends alerts: runs a.sh, for up to 1 second.",
      "Makes a page: runs a.sh, for up to 1 second.",
      "[constructor]: runs a.sh, for up to 1 second.",
    ]);
  });
});

const of = (...files: ReturnType<typeof pluginFile>[]) => pluginContents({ files });
const SAME = pluginFile("same", "one\n");

describe("the files to read", () => {
  it("are all of them where nothing is confirmed", () => {
    const now = of(pluginFile("a", ""), pluginFile("b", "one\ntwo", true));
    const read = filesToRead(now, null);
    expect([read.map(fileNote), filesSaid(read, now, true)]).toEqual([
      ["0 lines", "a program, 2 lines"],
      "2 files, all below.",
    ]);
  });

  it("are those that changed, are new, are gone or are marked otherwise, and the rest is counted", () => {
    const now = of(
      SAME,
      pluginFile("text", "2\n"),
      pluginFile("both", "2\n", true),
      pluginFile("on", "1\n", true),
      pluginFile("off", "1\n"),
      pluginFile("new", "1\n", true),
    );
    const was = of(
      SAME,
      pluginFile("text", "1\n"),
      pluginFile("both", "1\n"),
      pluginFile("on", "1\n"),
      pluginFile("off", "1\n", true),
      pluginFile("gone", "1\n"),
    );
    const read = filesToRead(now, was);
    expect(read.map((file) => `${file.kind}: ${fileNote(file)}`)).toEqual([
      "changed: 1 line",
      "changed: now a program, 1 line",
      "marked: now a program, its text is unchanged, 1 line",
      "marked: no longer a program, its text is unchanged, 1 line",
      "new: new, a program, 1 line",
      "removed: removed",
    ]);
    expect(filesSaid(read, now, false)).toBe(
      "4 files changed, 1 new file and 1 file removed. 1 other file is as you confirmed it, so it isn't shown.",
    );
  });

  it("are none where only something else changed", () => {
    expect(filesSaid(filesToRead(of(SAME), of(SAME)), of(SAME), false)).toBe(
      "Its files are as you confirmed them, so none is shown.",
    );
  });
});

describe("leftOut", () => {
  it("names what isn't part of the plugin, and counts the rest", () => {
    expect([leftOut([], 0), leftOut([".git"], 0), leftOut([".git", "venv"], 3)]).toEqual([
      null,
      "Left out, and no part of the plugin: .git.",
      "Left out, and no part of the plugin: .git, venv and 3 more.",
    ]);
  });
});
