import { chordCases } from "@bazhen/protocol/web";
import { describe, expect, it } from "vitest";
import { canonical, chordKeys, isApple, isAppleTouch } from "./keys.ts";

describe("isApple", () => {
  it("knows an iPad by its Mac user agent, and Windows as not Apple's", () => {
    const iPad =
      "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 Safari/605.1.15";
    const windows = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/140.0";
    expect([isApple(iPad), isApple(windows)]).toEqual([true, false]);
  });
});

describe("isAppleTouch", () => {
  it("tells an iPad from a Mac by its touch screen, and either from a touch-screen laptop", () => {
    const mac =
      "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 Safari/605.1.15";
    const phone = "Mozilla/5.0 (iPhone; CPU iPhone OS 26_2 like Mac OS X) AppleWebKit/605.1.15";
    const windows = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/140.0";
    expect([
      isAppleTouch(phone, 5),
      isAppleTouch(mac, 5),
      isAppleTouch(mac, 0),
      isAppleTouch(windows, 10),
    ]).toEqual([true, true, false, false]);
  });
});

/** The chord cases the daemon's grammar is held to as well, so the two can't drift. */
describe("chords", () => {
  it("holds the shared cases, a refusal among them, and reads each as the daemon does", () => {
    const cases = chordCases();
    expect(cases.length).toBeGreaterThan(0);
    expect(cases.some((c) => c.terminal === null)).toBe(true);
    expect(cases).toContainEqual({ chord: "mod+k", terminal: null, app: "mod+k" });
    expect(cases).toContainEqual({ chord: "shift+Mod+T", terminal: null, app: null });
    expect(
      cases.map(({ chord }) => [chord, canonical(chord, "terminal"), canonical(chord, "app")]),
    ).toEqual(cases.map(({ chord, terminal, app }) => [chord, terminal, app]));
  });

  it.each(chordCases())("reads $chord as the daemon does for a terminal", ({ chord, terminal }) => {
    expect(canonical(chord, "terminal")).toBe(terminal);
  });

  it.each(chordCases())("reads $chord as the daemon does for an app", ({ chord, app }) => {
    expect(canonical(chord, "app")).toBe(app);
  });
});

describe("chordKeys", () => {
  it("spells mod out as Command on Apple's platforms and Control and Shift elsewhere", () => {
    expect(chordKeys("mod+alt+k", true)).toBe("alt+meta+k");
    expect(chordKeys("mod+alt+k", false)).toBe("ctrl+alt+shift+k");
    expect(chordKeys("mod+ ", false)).toBe("ctrl+shift+ ");
  });

  it("leaves a chord without mod as it is", () => {
    expect(chordKeys("ctrl+shift+enter", true)).toBe("ctrl+shift+enter");
    expect(chordKeys("ctrl+shift+enter", false)).toBe("ctrl+shift+enter");
  });
});
