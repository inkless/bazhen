import { HISTORY_LINES, HOLDER_MAX_HISTORY_LINES, MAX_ROWS } from "@bazhen/protocol/web";
import { describe, expect, it } from "vitest";
import { scrollbackFor, startSnapshot } from "./snapshot.ts";

describe("a view's scrollback", () => {
  it("keeps the history its terminal keeps, and a screen more", () => {
    expect(scrollbackFor(250)).toBe(250 + MAX_ROWS);
  });

  it("keeps the default history when the daemon doesn't say how much its terminal keeps", () => {
    expect(scrollbackFor(null)).toBe(HISTORY_LINES + MAX_ROWS);
  });

  it("keeps no more than any terminal can, whatever a frame asks for", () => {
    expect(scrollbackFor(1_000_000_000)).toBe(HOLDER_MAX_HISTORY_LINES + MAX_ROWS);
  });

  it("is sized to the terminal's depth before the view clears for its snapshot", () => {
    const steps: string[] = [];
    const term = {
      options: {
        set scrollback(lines: number) {
          steps.push(`scrollback ${lines}`);
        },
      },
      reset: () => steps.push("reset"),
    };
    startSnapshot(term, 250);
    expect(steps).toEqual([`scrollback ${250 + MAX_ROWS}`, "reset"]);
  });
});
