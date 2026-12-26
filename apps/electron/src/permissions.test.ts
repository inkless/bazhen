import { describe, expect, it } from "vitest";
import { mayUse } from "./permissions.ts";

const ORIGIN = "http://127.0.0.1:7900";

describe("mayUse", () => {
  it("lets the pinned origin notify and write to the clipboard", () => {
    expect([
      mayUse("notifications", ORIGIN, ORIGIN),
      mayUse("clipboard-sanitized-write", `${ORIGIN}/needs-you`, ORIGIN),
    ]).toEqual([true, true]);
  });

  it.each([
    "clipboard-read",
    "media",
    "geolocation",
    "fileSystem",
    "openExternal",
    "display-capture",
    "fullscreen",
    "unknown",
  ])("refuses the pinned origin %s", (permission) => {
    expect(mayUse(permission, ORIGIN, ORIGIN)).toBe(false);
  });

  it.each(["https://example.com", "http://127.0.0.1:7901/", "about:srcdoc", "null", ""])(
    "refuses %j everything",
    (asker) => {
      expect([
        mayUse("notifications", asker, ORIGIN),
        mayUse("clipboard-sanitized-write", asker, ORIGIN),
      ]).toEqual([false, false]);
    },
  );
});
