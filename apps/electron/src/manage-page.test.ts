import { describe, expect, it } from "vitest";
import { type Managed, focusAfter, listBody } from "./manage-page.ts";

const HOME = { name: "PC", isNamed: true };
const computer = (id: string, more: Partial<Managed> = {}): Managed => ({
  id,
  name: `the ${id}`,
  destination: id,
  isAway: false,
  ...more,
});
const three = ["mac", "box", "nas"].map((id) => computer(id));

const texts = (body: string, tag: string) =>
  [...body.matchAll(new RegExp(`<${tag}[^>]*>([^<]*)</${tag}>`, "g"))].map(([, text]) => text);
/** The buttons of `body`: what each is called, and whether it is off. */
const buttons = (body: string) =>
  [...body.matchAll(/<button([^>]*)>([^<]*)/g)].map(([, has = "", text]) => [
    /aria-label="([^"]*)"/.exec(has)?.[1] ?? text,
    has.endsWith(" disabled"),
  ]);

describe("the page to manage computers", () => {
  it("lists the one you sit at first, then each with what is typed after ssh", () => {
    const body = listBody(HOME, [computer("mac"), computer("box", { isAway: true })]);
    expect([texts(body, "h2"), texts(body, "p")]).toEqual([
      ["PC", "the mac", "the box"],
      [
        "In the order of the strip.",
        "This computer. Its name is set in its config.toml.",
        "ssh mac",
        "ssh box",
        "Can't be reached now",
      ],
    ]);
  });

  it("says that this computer goes by its host name where config.toml gives it none", () => {
    const [, says] = texts(listBody({ name: "tower", isNamed: false }, three), "p");
    expect(says).toBe("This computer. This is its host name, as its config.toml gives it none.");
  });

  it("names each button for its computer and its place, with no move past an end", () => {
    expect(buttons(listBody(HOME, three.slice(0, 2)))).toEqual([
      ["Move the mac up, place 1 of 2", true],
      ["Move the mac down, place 1 of 2", false],
      ["Edit the mac", false],
      ["Remove, the mac", false],
      ["Move the box up, place 2 of 2", false],
      ["Move the box down, place 2 of 2", true],
      ["Edit the box", false],
      ["Remove, the box", false],
      ["Add a computer", false],
      ["Done", false],
    ]);
  });

  it("has nothing to move or remove where none was added", () => {
    const body = listBody(HOME, []);
    expect([texts(body, "p")[0], buttons(body).map(([name]) => name)]).toEqual([
      "You have added no other computer yet.",
      ["Add a computer", "Done"],
    ]);
  });

  it("holds what comes from another computer as text", () => {
    const body = listBody(HOME, [computer("x", { name: `<img src=x>"` })]);
    expect(body).not.toContain("<img");
    expect(body).toContain('aria-label="Remove, &#60;img src=x&#62;&#34;"');
  });
});

describe("the focus after a move", () => {
  it("stays on the way it went, and turns round at an end", () => {
    expect([
      focusAfter("up", "box", 1, 3),
      focusAfter("up", "box", 0, 3),
      focusAfter("down", "box", 1, 3),
      focusAfter("down", "box", 2, 3),
    ]).toEqual(["up-box", "down-box", "down-box", "up-box"]);
  });
});
