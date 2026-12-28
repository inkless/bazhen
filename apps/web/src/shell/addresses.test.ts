import { describe, expect, it } from "vitest";
import { type Here, destinationOf, shortName, soughtBy } from "./addresses.ts";
import { parseRoute } from "./routes.ts";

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

describe("what is looked for by an address", () => {
  it.each([
    ["/notebook/projects/lark/tasks/LK-1/a%20b.html?x#y", "projects/lark/tasks/LK-1/a b.html"],
    ["/tasks/LK-1/files/pictures/index.html", "LK-1/pictures/index.html"],
    ["/agents/agent_1/files/projects/lark/plan.md", "projects/lark/plan.md"],
    ["/tasks/LK-1", "LK-1"],
    ["/tasks/LK-1/files", "LK-1"],
  ])("is the file or the task whose page is at %s", (path, sought) => {
    expect(soughtBy(` ${SERVED}${path}\n`, page)).toBe(sought);
  });

  it("is what was typed where that is no such page's address", () => {
    const typed = [
      "LK-1/pictures/index.html",
      " two words ",
      "https://a.example/notebook/a.md",
      `${SERVED}/settings`,
      `${SERVED}/agents/agent_1`,
      `see ${SERVED}/tasks/LK-1`,
    ];
    expect(typed.map((text) => soughtBy(text, page))).toEqual(typed);
  });
});

/** What a link to the page at `path` says of it. */
function nameAt(path: string) {
  const route = parseRoute(path);
  return route === undefined ? null : shortName(route);
}

describe("what a link to a page says of it", () => {
  it.each([
    ["/notebook/projects/lark/tasks/LK-1/design.html", "LK-1/design.html"],
    ["/notebook/plan.md", "plan.md"],
    ["/tasks/LK-1/files/plan.md", "LK-1/plan.md"],
    ["/tasks/LK-1", "LK-1"],
    ["/settings", undefined],
    ["/notebook/projects/lark/notes/deep/a.md", "deep/a.md"],
  ])("is short for a file and a task, and nothing for another: %s", (path, name) => {
    expect(nameAt(path)).toBe(name);
  });

  it.each([
    ["/notebook/projects/lark/tasks/LK-1/pictures/index.html", "LK-1/pictures/index.html"],
    ["/tasks/LK-1/files/pictures/index.html", "LK-1/pictures/index.html"],
    ["/agents/agent_1/files/tasks/LK-1/pictures/index.html", "LK-1/pictures/index.html"],
    ["/notebook/projects/lark/tasks/LK-1/pictures/", "LK-1/pictures/"],
  ])("goes from the task on for what is in a task's folder: %s", (path, name) => {
    expect(nameAt(path)).toBe(name);
  });
});
