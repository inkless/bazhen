import { describe, expect, it } from "vitest";
import { Terminal } from "@xterm/headless";
import { type WheelAction, type WheelContext, onAlternateScreen, wheelAction } from "./wheel.ts";

const table: ReadonlyArray<readonly [string, WheelContext, WheelAction]> = [
  [
    "an agent with mouse reporting",
    { mouseTracking: "vt200", alternate: true, kind: "agent" },
    "app",
  ],
  [
    "a shell program with mouse reporting",
    { mouseTracking: "vt200", alternate: true, kind: "shell" },
    "app",
  ],
  [
    "an agent on the normal screen",
    { mouseTracking: "none", alternate: false, kind: "agent" },
    "local",
  ],
  [
    "a shell on the normal screen",
    { mouseTracking: "none", alternate: false, kind: "shell" },
    "local",
  ],
  [
    "a shell program on the alternate screen",
    { mouseTracking: "none", alternate: true, kind: "shell" },
    "arrows",
  ],
  [
    "an agent on the alternate screen",
    { mouseTracking: "none", alternate: true, kind: "agent" },
    "swallow",
  ],
  [
    "an agent on the alternate screen that asked only for presses",
    { mouseTracking: "x10", alternate: true, kind: "agent" },
    "swallow",
  ],
  [
    "a program on the normal screen that asked only for presses",
    { mouseTracking: "x10", alternate: false, kind: "shell" },
    "local",
  ],
];

describe("wheel routing", () => {
  it.each(table)("routes the wheel for %s", (_name, context, action) => {
    expect(wheelAction(context)).toBe(action);
  });
});

async function parsed(vt: string): Promise<Terminal> {
  const term = new Terminal({ cols: 20, rows: 4, allowProposedApi: true });
  await new Promise<void>((done) => term.write(vt, done));
  return term;
}

describe("whether a view is on the alternate screen", () => {
  it("follows the switches in its own bytes, with nothing from the daemon", async () => {
    const term = await parsed("shell\r\n\x1b[?1049hvim");
    const during = onAlternateScreen(term);
    await new Promise<void>((done) => term.write("\x1b[?1049l", done));
    expect([during, onAlternateScreen(term)]).toEqual([true, false]);
  });

  it("stays on the alternate screen until the view has parsed the bytes that leave it", async () => {
    const term = await parsed("shell\r\n\x1b[?1049hvim");
    const left = new Promise<void>((done) => term.write("\x1b[?1049l", done));
    // Written, not yet parsed: the wheel must still go to the program, whose screen this is.
    const pending = onAlternateScreen(term);
    await left;
    expect([pending, onAlternateScreen(term)]).toEqual([true, false]);
  });
});
