import { array, check, constantFrom, json, oneof, property, string } from "fast-check";
import { describe, expect, it } from "vitest";
import {
  AFTER_MAX,
  BEFORE_MAX,
  LINE_MAX,
  MESSAGE_MAX,
  type Said,
  asks,
  reader,
  shownLine,
} from "./lines.ts";

const ID = "host_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";
const PASS = "3q2-7wAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
const line = (said: object) => `bazhen-remote ${JSON.stringify(said)}\n`;
const greets = (fields: object = {}) =>
  line({ v: 1, greeting: { daemonId: ID, port: 7900, version: "0.1.0", ...fields } });
const gives = (pass: unknown = PASS) => line({ v: 1, pass: { pass, expiresInMs: 600_000 } });
const refuses = (message: unknown, v = 1) => line({ v, refused: { code: "revoked", message } });

const settledOn = (speaks: number): Said => ({
  kind: "greeting",
  greeting: { daemonId: ID, port: 7900, name: null, speaks },
});
const GREETED = settledOn(1);
const GIVEN: Said = { kind: "pass", pass: PASS };
const UNREADABLE: Said = { kind: "unreadable" };

const bytes = (text: string) => new TextEncoder().encode(text);
/** What an app of version `own` understands of `parts`, each of which comes in one read. */
const readAs = (own: number | undefined, ...parts: string[]) => {
  const take = reader(() => 0, own);
  return parts.flatMap((part) => take(bytes(part)));
};
const read = (...parts: string[]) => readAs(undefined, ...parts);

describe("the lines of another computer's Bazhen", () => {
  it("say who it is and give passes, among what a login there prints", () => {
    const said = read(
      `Welcome\n\u001b]0;title\u0007`,
      greets({ name: "Mac" }),
      "a word\n",
      gives(),
      gives(),
    );
    const greeting = { daemonId: ID, port: 7900, name: "Mac", speaks: 1 };
    expect(said).toEqual([{ kind: "greeting", greeting }, GIVEN, GIVEN]);
  });

  it("are read alike however the reads cut them", () => {
    const all = `noise é\n${greets({ name: "Büro 🖥️" })}${gives()}`;
    const whole = read(all);
    const take = reader(() => 0);
    const singly = [...bytes(all)].flatMap((byte) => take(Uint8Array.of(byte)));
    expect(whole.map(({ kind }) => kind)).toEqual(["greeting", "pass"]);
    expect(singly).toEqual(whole);
  });

  it("count only once they have ended", () => {
    expect(read(greets().trimEnd())).toEqual([]);
  });

  it("may hold fields and kinds this app doesn't know", () => {
    const said = read(
      line({ v: 1, hello: {} }),
      line({ v: 1, more: 1, greeting: { daemonId: ID, port: 7900, version: 2, more: [] } }),
      line({ v: 1, other: { pass: PASS } }),
      gives(),
    );
    expect(said).toEqual([GREETED, GIVEN]);
  });

  it.each([
    ["no JSON", "bazhen-remote {oops\n"],
    ["a list", "bazhen-remote {}\n"],
    ["no version", line({ greeting: { daemonId: ID, port: 7900 } })],
    ["a version in words", line({ v: "1", greeting: { daemonId: ID, port: 7900 } })],
    ["version 0", line({ v: 0, greeting: { daemonId: ID, port: 7900 } })],
    ["a version below", line({ v: -1, greeting: { daemonId: ID, port: 7900 } })],
    ["half a version", line({ v: 1.5, greeting: { daemonId: ID, port: 7900 } })],
    ["a greeting that is none", line({ v: 1, greeting: "hello" })],
    ["a greeting that is null", line({ v: 1, greeting: null })],
    ["an id of another kind", greets({ daemonId: "dev_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d" })],
    ["an id that leads elsewhere", greets({ daemonId: `../${ID}` })],
    ["an id with a line after it", greets({ daemonId: `${ID}\n` })],
    ["no id", greets({ daemonId: undefined })],
    ["a port in words", greets({ port: "7900" })],
    ["port 0", greets({ port: 0 })],
    ["a port past the last", greets({ port: 65_536 })],
    ["half a port", greets({ port: 1.5 })],
    ["a name that is none", greets({ name: 7 })],
    ["an empty name", greets({ name: " " })],
    ["a name of two lines", greets({ name: "Mac\nPC" })],
    ["a name that turns the text around", greets({ name: "Mac\u202eCP" })],
    ["a name with what draws as nothing", greets({ name: "M\u200bac" })],
    ["a name of 65 characters", greets({ name: "m".repeat(65) })],
    ["a pass before the greeting", gives()],
  ])("end the reading before the greeting with %s", (_what, wrong) => {
    expect(read(wrong, greets(), gives())).toEqual([UNREADABLE]);
  });

  it.each([
    ["a pass that is none", gives(7)],
    ["an empty pass", gives("")],
    ["a pass that would end its header", gives(`${PASS}\r\nCookie: a`)],
    ["a pass without end", gives("a".repeat(513))],
    ["another greeting", greets()],
    ["a refusal without words", refuses(undefined)],
  ])("end the reading after the greeting with %s", (_what, wrong) => {
    expect(read(greets(), wrong, gives())).toEqual([GREETED, UNREADABLE]);
  });

  it.each(["🖥".repeat(64), "My  Mac", "Büro \u00a0 🖥️"])("take the name %s as it is", (name) => {
    expect(read(greets({ name }))).toMatchObject([{ greeting: { name } }]);
  });

  it("end the reading once one is longer than any of the command's", () => {
    const most = `bazhen-remote {"v":1,"x":"`.length + `"}`.length;
    const long = (length: number) => line({ v: 1, x: "a".repeat(length - most) });
    expect(read(greets(), long(LINE_MAX), gives())).toEqual([GREETED, GIVEN]);
    expect(read(greets(), long(LINE_MAX + 1), gives())).toEqual([GREETED, UNREADABLE]);
    expect(read(greets(), "a".repeat(LINE_MAX + 1))).toEqual([GREETED, UNREADABLE]);
  });

  it("end the reading where the greeting doesn't come", () => {
    const noise = `${"a".repeat(1_023)}\n`;
    const room = Math.floor((BEFORE_MAX - greets().length) / noise.length);
    expect(read(noise.repeat(room), greets())).toEqual([GREETED]);
    expect(read(noise.repeat(BEFORE_MAX / noise.length + 1), greets())).toEqual([UNREADABLE]);
  });

  it("end the reading where more comes in a minute than passes ever need", () => {
    let now = 0;
    const take = reader(() => now);
    const takes = (text: string) => take(bytes(text));
    expect(takes(greets())).toEqual([GREETED]);
    const minutes = Array.from({ length: 5 }, () => {
      const said = takes(`${"\n".repeat(AFTER_MAX - gives().length)}${gives()}`);
      now += 60_000;
      return said;
    });
    expect(minutes).toEqual(minutes.map(() => [GIVEN]));
    expect(takes("\n".repeat(AFTER_MAX))).toEqual([]);
    now += 59_999;
    expect(takes(`\n${gives()}`)).toEqual([UNREADABLE]);
    now += 60_000;
    expect(takes(gives())).toEqual([]);
  });

  it("tell in their own words why the command goes no further, and nothing after", () => {
    const refused = { kind: "refused", code: "revoked", message: "Removed. Add it again." };
    expect(read(refuses("Removed.\n\tAdd it\u202e again."), greets())).toEqual([refused]);
    expect(read(greets(), refuses("Removed. Add it again."), gives())).toEqual([GREETED, refused]);
  });

  it("tell why in every version of theirs", () => {
    expect(read(refuses("Update.", 9))).toMatchObject([{ kind: "refused", message: "Update." }]);
  });

  it("tell which side is to be updated", () => {
    const says = [7, 3].map((v) => line({ v, greeting: { daemonId: ID, port: 7900 } }));
    expect(says.map((said) => readAs(5, said, greets()))).toEqual([
      [{ kind: "version", older: "app" }],
      [{ kind: "version", older: "bazhen" }],
    ]);
  });

  it("are read from a Bazhen one version apart, and settle on the lower", () => {
    const says = [4, 5, 6].map((v) => [
      line({ v, greeting: { daemonId: ID, port: 7900 } }),
      line({ v: Math.min(v, 5), pass: { pass: PASS, expiresInMs: 600_000 } }),
    ]);
    expect(says.map((said) => readAs(5, ...said))).toEqual([
      [settledOn(4), GIVEN],
      [settledOn(5), GIVEN],
      [settledOn(5), GIVEN],
    ]);
  });

  it("never throw, and never say what they don't hold", () => {
    const parts = oneof(
      constantFrom("bazhen-remote ", "{", "}", "\n", greets(), gives(), refuses("no")),
      string({ unit: "binary" }),
      json(),
      json().map((said) => `bazhen-remote {"v":1,"greeting":${said}}\n`),
      json().map((said) => `bazhen-remote {"v":1,"pass":${said}}\n`),
    );
    const allowed = /^(?:greeting(?: pass)*)?(?:(?:^| )(?:refused|version|unreadable))?$/;
    const { counterexample } = check(
      property(array(parts, { maxLength: 12 }), (all) =>
        allowed.test(
          read(...all)
            .map(({ kind }) => kind)
            .join(" "),
        ),
      ),
    );
    expect(counterexample).toBeNull();
  });
});

describe("a line to show", () => {
  it("is one line, cut to its length, with nothing hidden in it", () => {
    const text = `Permission \u001b[31mdenied\r\n (publickey).\u200b ${"a".repeat(MESSAGE_MAX)}`;
    const shown = shownLine(text, 40);
    expect(shown).toBe("Permission [31mdenied (publickey). aaaa…");
  });

  it("is empty where nothing of it shows", () => {
    const blank = ["\u3164", "\u034f\u00ad", "\u2800 ", "\ufe0f"].map((text) =>
      shownLine(text, 40),
    );
    expect(blank).toEqual(["", "", "", ""]);
    expect(shownLine("P\u00adC \u{1f5a5}\ufe0f", 40)).toBe("PC \u{1f5a5}\ufe0f");
  });
});

describe("the app's line", () => {
  it("names the app in one line, as the command takes it", () => {
    const said = asks(4, "0".repeat(32), `PC\n${"a".repeat(80)}`);
    expect(said.endsWith("\n")).toBe(true);
    expect(JSON.parse(said)).toEqual({
      v: 4,
      id: "0".repeat(32),
      name: `PC ${"a".repeat(60)}…`,
    });
  });
});
