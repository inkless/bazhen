import { describe, expect, it } from "vitest";
import { type Here, destinationOf } from "./addresses.ts";

const ORIGIN = "https://bazhen.example";
const SERVED = "http://127.0.0.1:7900";
const page = (address: string, here: Here = { origin: ORIGIN, served: SERVED }) =>
  destinationOf(address, here);
const TASK = { name: "task", id: "LK-1" };

describe("where an address leads", () => {
  it("is the page of this Bazhen it names, by the page's origin or the daemon's own address", () => {
    const at = ["https://bazhen.example", SERVED, "http://localhost:7900", "http://[::1]:7900"];
    expect(at.map((origin) => page(`${origin}/tasks/LK-1?a#b`))).toEqual(
      at.map((origin) => ({ address: `${origin}/tasks/LK-1?a#b`, route: TASK })),
    );
    const local = { origin: "http://localhost:7900", served: null };
    expect(page(`${SERVED}/tasks/LK-1`, local)).toMatchObject({ route: TASK });
    expect(page(`${SERVED}/notebook/a/b%20c.html`)).toMatchObject({
      route: { name: "notebook-file", path: "a/b c.html" },
    });
  });

  it("is a site for every other http(s) address, one on another port or by https among them", () => {
    const sites = [
      "http://127.0.0.1:7901/tasks/LK-1",
      "https://127.0.0.1:7900/tasks/LK-1",
      "http://bazhen.example/tasks/LK-1",
      "https://bazhen.example.evil.example/tasks/LK-1",
      "https://a.example/",
    ];
    expect(sites.map((site) => page(site))).toEqual(
      sites.map((site) => ({ address: site, outside: site })),
    );
    const unsaid = { origin: ORIGIN, served: null };
    expect(page(`${SERVED}/tasks`, unsaid)).toMatchObject({ outside: `${SERVED}/tasks` });
  });

  it("is said as the browser reads it, letters that look like others spelled out", () => {
    expect(page("HTTPS://\u0430.example/\u202Ex")).toEqual({
      address: "https://xn--80a.example/%E2%80%AEx",
      outside: "https://xn--80a.example/%E2%80%AEx",
    });
  });

  it("is the notebook's own page of a file for that file as the daemon serves it", () => {
    expect(page(`${SERVED}/v1/files/tasks/LK-1/a%20b.html?x`)).toEqual({
      address: `${SERVED}/v1/files/tasks/LK-1/a%20b.html?x`,
      route: { name: "notebook-file", path: "tasks/LK-1/a b.html" },
    });
  });

  it("is nowhere for what isn't http(s), hides whose it is, is too long or is no page here", () => {
    const none = [
      "javascript:alert(1)",
      " JaVaScRiPt:alert(1)",
      "java\nscript:alert(1)",
      "vbscript:x",
      "mailto:a@b.example",
      "//a.example/b",
      "file:///etc/passwd",
      "data:text/html,x",
      `blob:${ORIGIN}/a`,
      "/tasks",
      "a.example",
      "https://bazhen.example@evil.example/",
      "https://:secret@evil.example/",
      `https://a.example/${"x".repeat(2048)}`,
      `${ORIGIN}/v1/state`,
      `${SERVED}/v1/files/../state`,
      `${ORIGIN}/nothing/here`,
    ];
    expect(none.map((address) => page(address))).toEqual(none.map(() => null));
  });
});
