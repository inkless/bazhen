import { describe, expect, it } from "vitest";
import type { StreamStatus } from "../client/terminal-stream.ts";
import { WHOLE } from "./sight.ts";
import {
  drivenWords,
  followWords,
  gridWords,
  imageWords,
  liveWords,
  overScreen,
  takenWords,
  uncopiedWords,
  wellWords,
} from "./words.ts";

const attached = (over: object = {}): StreamStatus => ({
  kind: "attached",
  driving: false,
  driven: null,
  late: false,
  ...over,
});
const GRID = { cols: 46, rows: 31 };

describe("who a terminal is driven from", () => {
  it("names the device and the grid it gave the terminal", () => {
    expect(drivenWords(attached({ driven: { device: "Phone" } }), GRID)).toBe(
      "Driven from Phone · 46×31",
    );
  });

  it("says another view when the driver's device has no name", () => {
    expect(drivenWords(attached({ driven: { device: null } }), null)).toBe(
      "Driven from another view",
    );
  });

  it("is said only by an attached view while another drives", () => {
    const views = [
      attached({ driving: true, driven: { device: "Phone" } }),
      attached(),
      { kind: "reconnecting", why: null },
    ] satisfies StreamStatus[];
    expect(views.map((status) => drivenWords(status, GRID))).toEqual([null, null, null]);
  });
});

describe("what the well says over the screen", () => {
  it("is nothing while the view is attached and the daemon answers", () => {
    expect([wellWords(attached()), wellWords(attached({ driving: true }))]).toEqual([null, null]);
  });

  it("is that the connection is being checked, where keys typed now may go nowhere", () => {
    expect(wellWords(attached({ driving: true, late: true }))).toBe("Checking the connection…");
  });

  it("is that it reconnects, with the daemon's own words under it once there are any", () => {
    expect([
      wellWords({ kind: "reconnecting", why: null }),
      wellWords({ kind: "reconnecting", why: "its holder can't be reached" }),
    ]).toEqual(["Reconnecting…", "Reconnecting…\nits holder can't be reached"]);
  });

  it("is why the view ended, with the daemon's own words when it refused", () => {
    expect([
      wellWords({ kind: "ended", why: "closed" }),
      wellWords({ kind: "ended", why: "refused", message: "no such terminal" }),
    ]).toEqual(["The terminal has closed.", "The daemon refused this view: no such terminal"]);
  });
});

describe("what the status row says of a view's place", () => {
  it("is that it follows new output, while attached to get any", () => {
    const now = { following: true, behind: 0, alternate: false };
    expect([
      followWords(attached(), now),
      followWords({ kind: "reconnecting", why: null }, now),
    ]).toEqual(["Following new output", null]);
  });

  it("is that its place is held once scrolled back, and that output came in only if some did", () => {
    expect(
      [0, 3].map((behind) =>
        followWords(attached(), { following: false, behind, alternate: false }),
      ),
    ).toEqual(["Position held", "Position held · new output below"]);
  });

  it("is nothing on a program's alternate screen, which may be scrolled back itself", () => {
    expect(followWords(attached(), { following: true, behind: 0, alternate: true })).toBeNull();
  });
});

describe("the button back to the newest output", () => {
  it("counts the lines that came in, if any did", () => {
    expect(
      [0, 1, 12].map((behind) => liveWords({ following: false, behind, alternate: false })),
    ).toEqual(["Back to live ↓", "1 new line · Live ↓", "12 new lines · Live ↓"]);
  });
});

const say = (over: object) => gridWords(attached(), GRID, { ...WHOLE, ...over });

describe("the grid's size in the status row", () => {
  it("is the size alone while this view drives, and nothing until it is attached", () => {
    expect(gridWords(attached({ driving: true }), GRID, WHOLE)).toBe("46×31");
    expect(gridWords({ kind: "reconnecting", why: null }, GRID, WHOLE)).toBeNull();
  });

  it("says how another view's grid is shown", () => {
    expect([
      say({}),
      say({ scaled: true }),
      say({ clipped: true }),
      say({ scaled: true, clipped: true }),
      say({ scaled: true, clipped: true, byHand: true }),
    ]).toEqual([
      "46×31",
      "46×31 · scaled",
      "46×31 · follows the cursor",
      "46×31 · scaled, follows the cursor",
      "46×31 · scaled",
    ]);
  });
});

describe("what the sheet says of a terminal's text", () => {
  const whole = { text: "one", fullScreen: false, isCut: false };

  it("says nothing of a text that is all there", () => {
    expect(takenWords(whole)).toBeNull();
  });

  it("says a terminal has no text, a full-screen program's too", () => {
    const empty = { ...whole, text: "" };
    expect([takenWords(empty), takenWords({ ...empty, fullScreen: true })]).toEqual([
      "This terminal has no text yet.",
      "This terminal has no text yet.",
    ]);
  });

  it("says what was left out, and that a full-screen program has the rest", () => {
    expect([
      takenWords({ ...whole, isCut: true }),
      takenWords({ ...whole, fullScreen: true }),
    ]).toEqual([
      "Only the latest lines. Older ones are left out.",
      "Only what is on the screen. To copy something earlier, close this and scroll to it first.",
    ]);
  });
});

it("says how a text that wasn't copied begins, and whether it still can be", () => {
  const text = "one\ntwo";
  expect([
    uncopiedWords({ text, canCopy: true }),
    uncopiedWords({ text, canCopy: false }),
    uncopiedWords("too long"),
  ]).toEqual([
    "Not copied yet: “one two”",
    "Not copied, as this page can't use the clipboard: “one two”",
    "Not copied: the text is longer than 1 MB.",
  ]);
});

it("puts one thing over the screen: its own words, a refused image, a copy, then an image on its way", () => {
  const [copy, refused] = ["too long", { why: "too large" }] as const;
  expect([
    overScreen("Reconnecting…", refused, copy),
    overScreen(null, refused, copy),
    overScreen(null, "uploading", copy),
    overScreen(null, "uploading", null),
    overScreen(null, null, null),
  ]).toEqual(["words", "image", "uncopied", "image", null]);
});

it("says why an image wasn't pasted, in the daemon's words where they are all there is", () => {
  expect([
    imageWords({ why: "not a picture" }),
    imageWords({ why: "can't type" }),
    imageWords({ why: "failed", message: "couldn't reach the daemon" }),
  ]).toEqual([
    "Image not pasted: only a PNG, JPEG, GIF or WebP can be.",
    "Image not pasted: this terminal wasn't taking what you type. Paste it again.",
    "Image not pasted: couldn't reach the daemon.",
  ]);
});
