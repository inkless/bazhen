import { describe, expect, it } from "vitest";
import { whereTo } from "./navigation.ts";

const ORIGIN = "http://127.0.0.1:7900";

describe("whereTo", () => {
  it("keeps the pinned origin's pages in the window", () => {
    expect([whereTo(`${ORIGIN}/`, ORIGIN), whereTo(`${ORIGIN}/tasks/LK-1?a#b`, ORIGIN)]).toEqual([
      "window",
      "window",
    ]);
  });

  it.each([
    "https://github.com/",
    "http://127.0.0.1:7901/",
    "http://localhost:7900/",
    "https://127.0.0.1:7900/",
    "http://127.0.0.1:7900@example.com/",
    "http://127.0.0.1.example.com:7900/",
  ])("gives %s, another web address, to the browser", (url) => {
    expect(whereTo(url, ORIGIN)).toBe("browser");
  });

  it.each(["/v1/files/a.html", "/v1/files/tasks/LK-1/a%20b.html?a#b", "/x/../v1/files/a.html"])(
    "gives a file, at %s, to the browser",
    (path) => {
      expect(whereTo(`${ORIGIN}${path}`, ORIGIN)).toBe("browser");
    },
  );

  it.each([
    `blob:${ORIGIN}/0190a1b2`,
    "data:text/html,hello",
    "file:///etc/passwd",
    "javascript:alert(1)",
    "about:blank",
    "vscode://file/etc/passwd",
    "ssh://example.com",
    "not an address",
  ])("takes %s nowhere", (url) => {
    expect(whereTo(url, ORIGIN)).toBe("nowhere");
  });
});
