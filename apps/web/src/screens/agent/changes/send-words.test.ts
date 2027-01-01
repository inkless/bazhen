// @vitest-environment happy-dom
import { Fragment, type ReactNode } from "react";
import { afterEach, describe, expect, it } from "vitest";
import type { Send } from "../../../subjects/sends.ts";
import { clear, draw } from "../page.fixture.ts";
import { MOST_SENT } from "./message.ts";
import { type Doing, failedWords, sentWords, whyOff } from "./send-words.tsx";

afterEach(clear);

const IDLE: Doing = { state: "running", activity: "idle" };
const ASKS: Doing = { state: "running", activity: "needs_approval" };

const saying = (words: string): unknown => expect.stringContaining(words);
/** The words of `node`, those only heard among them. */
const read = (node: ReactNode) => draw(Fragment, { children: node }).box.textContent;

describe("whyOff", () => {
  it.each<[string, Doing, number, unknown]>([
    ["is idle", IDLE, 1, ""],
    ["works", { state: "running", activity: "working" }, MOST_SENT, ""],
    [
      "asks a question",
      { state: "running", activity: "waiting_input" },
      1,
      saying("waits for your answer"),
    ],
    ["asks for approval", ASKS, 1, saying("waits for your answer")],
    ["has ended, whatever it did last", { ...ASKS, state: "exited" }, 1, saying("has ended")],
    ["would get too much", IDLE, MOST_SENT + 1, saying("too long")],
  ])("knows whether an agent that %s can be sent to", (_, doing, length, why) => {
    expect(read(whyOff("@LK-214", doing, length))).toEqual(why);
  });
});

describe("failedWords", () => {
  it.each<[Send | null, unknown]>([
    [null, ""],
    [{ status: "sending" }, ""],
    [{ status: "sent", count: 1, at: 0 }, ""],
    [{ status: "refused", why: "No.", key: "k", body: "" }, saying("No.")],
  ])("says what came of a send: %#", (send, words) => {
    expect(read(failedWords(send))).toEqual(words);
  });
});

it.each([
  [1, "1 comment sent at "],
  [3, "3 comments sent at "],
])("says when %i were sent", (count, words) => {
  const at = new Date(2026, 11, 26, 10, 5);
  const time = new Intl.DateTimeFormat(undefined, { timeStyle: "short" }).format(at);
  expect(sentWords({ count, at: at.getTime() })).toBe(`${words}${time}`);
});
