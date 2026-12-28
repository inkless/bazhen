import { describe, expect, it } from "vitest";
import { letterOf, onGround, schemeOf, stripBody } from "./strip.ts";

const QUIET = { isAway: false, count: 0, key: null };
const PC = { ...QUIET, id: "home", name: "PC", destination: null, isShown: true };
const BOX = { ...QUIET, id: "host_1", name: "dev box", destination: "me@box", isShown: false };

describe("the strip", () => {
  it("has a link for each computer, the shown one marked, and one to add another", () => {
    const body = stripBody([PC, BOX]);
    expect(body.match(/href="[^"]*"/g)).toEqual([
      'href="bazhen-app:show?whom=home"',
      'href="bazhen-app:show?whom=host_1"',
      'href="bazhen-app:add"',
    ]);
    expect(body.match(/<a id="home"[^>]*>/)?.[0]).toContain('aria-current="page"');
    expect(body.match(/<a id="host_1"[^>]*>/)?.[0]).not.toContain("aria-current");
  });

  it("says of a computer that it can't be reached", () => {
    const body = stripBody([{ ...BOX, isAway: true }]);
    expect(body).toContain(`title="dev box (ssh me@box): can&#39;t be reached" class="away"`);
  });

  it("says where each computer is, in sight where two names look alike", () => {
    const apart = stripBody([PC, BOX]);
    expect(apart.match(/title="[^"]*"/g)?.slice(0, 2)).toEqual([
      'title="PC (this computer)"',
      'title="dev box (ssh me@box)"',
    ]);
    expect(apart).not.toContain("<small>");
    const alike = stripBody([PC, { ...BOX, name: "РС" }, { ...BOX, name: "Mac" }]);
    expect(alike.match(/<small>[^<]*/g)).toEqual(["<small>here", "<small>me@box"]);
  });

  it("counts what needs the person there, and names its key", () => {
    const body = stripBody([
      { ...PC, count: 1, key: "Ctrl+Alt+1" },
      { ...BOX, count: 100 },
    ]);
    expect(body.match(/title="[^"]*"/g)?.slice(0, 2)).toEqual([
      'title="PC (this computer), 1 needs you. Ctrl+Alt+1"',
      'title="dev box (ssh me@box), 100 need you"',
    ]);
    expect(body.match(/<i [^/]*/g)).toEqual([
      '<i aria-label="1 needs you">1<',
      '<i aria-label="100 need you">99+<',
    ]);
    expect(stripBody([PC])).not.toContain("<i");
  });

  it("holds a computer's name as text", () => {
    const body = stripBody([{ ...PC, id: `"><b>`, name: "<script>" }]);
    expect(body).not.toContain("<script>");
    expect(body).toContain(`<a id="&#34;&#62;&#60;b&#62;"`);
  });
});

describe("a computer's letter", () => {
  it("is its first, or the whole of a name as short as PC", () => {
    expect(["dev box", "PC", "élan", "🖥 desk", " Mac "].map(letterOf)).toEqual([
      "D",
      "PC",
      "É",
      "🖥",
      "M",
    ]);
  });
});

describe("the strip's colours", () => {
  it("are a light page's or a dark one's, as the ground is", () => {
    expect(["#ffffff", "#fcfcfa", "#fbf1c7", "#282828", "#000000"].map(schemeOf)).toEqual([
      "light",
      "light",
      "light",
      "dark",
      "dark",
    ]);
    expect(onGround("#282828")).toContain("color-scheme: dark; --ground: #282828");
  });
});
