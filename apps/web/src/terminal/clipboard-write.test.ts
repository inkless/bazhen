import { expect, it } from "vitest";
import { MOST_COPIED_BYTES, beginning, writtenText } from "./clipboard-write.ts";
import { base64 } from "./terminal.fixture.ts";

it("reads the text a program writes to the clipboard, whichever way it names the clipboard", () => {
  const text = "naïve → 日本\n\tend";
  expect(["c", "", "pc", "s0"].map((to) => writtenText(`${to};${base64(text)}`))).toEqual([
    { text },
    { text },
    { text },
    null,
  ]);
});

it("reads nothing from a question, an empty write, or bytes that aren't text", () => {
  const bad = [
    "c;?",
    "c;",
    "c",
    "",
    "c;not base64!",
    "c;YQ==YQ==",
    `c;${base64(" ").trim().slice(0, 1)}`,
    `c;${base64(Uint8Array.of(0xff, 0xfe))}`,
    `p;${base64("primary")}`,
  ];
  expect(bad.map(writtenText)).toEqual(bad.map(() => null));
});

it("takes a text up to the most it copies, and says one past it is too long", () => {
  const most = "a".repeat(MOST_COPIED_BYTES);
  expect(writtenText(`c;${base64(most)}`)).toEqual({ text: most });
  expect(writtenText(`c;${base64(`${most}a`)}`)).toBe("too long");
  // In bytes, as three of them are one character here.
  expect(writtenText(`c;${base64("日".repeat(MOST_COPIED_BYTES / 2))}`)).toBe("too long");
});

it("shows the beginning of a text on one line, with nothing in it that hides or reorders", () => {
  expect([
    beginning("  two\n\n lines\t "),
    beginning("safe\u202Etxt.exe\u0007\u200B end"),
    beginning("é".repeat(61)),
    beginning("👩".repeat(60)),
  ]).toEqual(["two lines", "safe txt.exe end", `${"é".repeat(60)}…`, "👩".repeat(60)]);
});
