import { describe, expect, it } from "vitest";
import { Heartbeat } from "./heartbeat.ts";

const beats = (heart: Heartbeat, count: number) =>
  Array.from({ length: count }, () => heart.beat());

describe("a socket's heartbeat", () => {
  it("is late after one unanswered beat, and dead after two", () => {
    expect(beats(new Heartbeat(), 3)).toEqual(["on time", "late", "dead"]);
  });

  it("is on time again once a late socket answers", () => {
    const heart = new Heartbeat();
    const seen = beats(heart, 2);
    heart.heard();
    expect([...seen, ...beats(heart, 2)]).toEqual(["on time", "late", "on time", "late"]);
  });

  it("doesn't count the first beat after the page is shown again", () => {
    const heart = new Heartbeat();
    const seen = beats(heart, 2);
    heart.resumed();
    expect([...seen, ...beats(heart, 2)]).toEqual(["on time", "late", "late", "dead"]);
  });
});
