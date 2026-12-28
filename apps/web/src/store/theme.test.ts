import type { Colours } from "@bazhen/protocol/web";
import { themeStore, type Theme } from "@bazhen/web-ui/theme.ts";
import { afterEach, describe, expect, it, vi } from "vitest";
import { fakeStores } from "./stores.fixture.ts";
import { createThemeChoice } from "./theme.ts";

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));
const kept = (count: number) => ({
  kept: Array.from({ length: count }, (_, n) => `term_0000000000007000800000000000000${n}`),
});

/**
 * The choice on a page that kept `stored`, of a device that is `device`, over a daemon whose answers,
 * in order, are `answers`; the last one goes on.
 */
function open(
  { stored = null, device = "light" }: { stored?: Theme | null; device?: "light" | "dark" },
  ...answers: (() => unknown)[]
) {
  const { client, sent } = fakeStores(() =>
    (answers.length > 1 ? answers.shift() : answers[0])?.(),
  );
  const items = new Map<string, string>(stored === null ? [] : [["bazhen.theme", stored]]);
  const root: { dataset: Record<string, string> } = { dataset: {} };
  const page = themeStore({
    storage: {
      read: (key) => items.get(key) ?? null,
      write: (key, value) => {
        if (value === null) items.delete(key);
        else items.set(key, value);
      },
    },
    root,
    matchMedia: () => ({ matches: device === "dark", addEventListener: () => undefined }),
    events: { addEventListener: () => undefined },
  });
  const logged: string[] = [];
  const choice = createThemeChoice(client, page, (message) => logged.push(message));
  return {
    choice,
    logged,
    /** The theme as the page is drawn in it, and as its next first paint will be. */
    drawn: () => [root.dataset["theme"] ?? "system", items.get("bazhen.theme") ?? "system"],
    /** Whose colours, likewise. */
    colours: () => [root.dataset["colors"] ?? "bazhen", items.get("bazhen.colours") ?? "bazhen"],
    asked: () => sent.flatMap((s) => (s.type === "act" ? [[s.path, s.body]] : [])),
  };
}

const theme = (chosen: Theme) => ["/v1/theme", { theme: chosen }];
const look = (looks: "light" | "dark") => ["/v1/theme/look", { look: looks }];
const colours = (chosen: Colours) => ["/v1/theme/colours", { colours: chosen }];
const refused = () => Promise.reject(new Error("shut"));

afterEach(() => vi.useRealTimers());

describe("the theme choice", () => {
  it("draws the page as the daemon tells, and remembers it for the next first paint", () => {
    const page = open({ stored: "light" });
    page.choice.told({ theme: "dark", look: "dark", colours: "bazhen" });
    expect([page.drawn(), page.asked()]).toEqual([["dark", "dark"], []]);
  });

  it("draws a choice at once, and keeps it until the daemon tells of itself again", async () => {
    const page = open({}, () => kept(2));
    page.choice.told({ theme: "light", look: "light", colours: "bazhen" });
    page.choice.choose("dark");
    const seen = [page.drawn(), page.choice.outcome()];
    await settle();
    seen.push(page.drawn(), page.choice.outcome());
    expect([seen, page.asked()]).toEqual([
      [["dark", "dark"], null, ["dark", "dark"], { kept: 2, older: 0 }],
      [theme("dark")],
    ]);
  });

  it("goes back to the daemon's theme if a choice fails, and gives why", async () => {
    const page = open({}, refused);
    page.choice.told({ theme: "light", look: "light", colours: "bazhen" });
    page.choice.choose("dark");
    await settle();
    expect([page.drawn(), page.choice.outcome()]).toEqual([
      ["light", "light"],
      { error: new Error("shut") },
    ]);
  });

  it("goes back to the theme before a choice that fails before the daemon told of any", async () => {
    const page = open({ stored: "light" }, refused);
    page.choice.choose("dark");
    await settle();
    expect(page.drawn()).toEqual(["light", "light"]);
  });

  it("isn't drawn back by what the daemon tells while a choice is under way", async () => {
    const answer = Promise.withResolvers();
    const page = open({}, () => answer.promise);
    page.choice.choose("dark");
    page.choice.told({ theme: "light", look: "light", colours: "bazhen" });
    const during = page.drawn();
    page.choice.told({ theme: "dark", look: "dark", colours: "bazhen" });
    answer.resolve(kept(0));
    await settle();
    expect([during, page.drawn()]).toEqual([
      ["dark", "dark"],
      ["dark", "dark"],
    ]);
  });

  it("asks one at a time while choices come quickly, and ends with the last", async () => {
    const first = Promise.withResolvers();
    const page = open(
      {},
      () => first.promise,
      () => kept(0),
    );
    for (const chosen of ["dark", "light", "dark", "light"] as const) page.choice.choose(chosen);
    const underWay = page.asked().length;
    first.resolve(kept(1));
    await settle();
    expect([underWay, page.asked(), page.drawn(), page.choice.outcome()]).toEqual([
      1,
      [theme("dark"), theme("light")],
      ["light", "light"],
      { kept: 0, older: 0 },
    ]);
  });

  it("wakes who watches for a choice, for what came of it and for what the daemon tells", async () => {
    const page = open({}, () => kept(0));
    const seen: unknown[] = [];
    page.choice.subscribe(() => seen.push([page.choice.theme(), page.choice.outcome()]));
    page.choice.choose("dark");
    await settle();
    page.choice.told({ theme: "light", look: "light", colours: "bazhen" });
    expect(seen).toEqual([
      ["dark", null],
      ["dark", { kept: 0, older: 0 }],
      ["light", { kept: 0, older: 0 }],
    ]);
  });
});

describe("the choice of colours", () => {
  const GRUVBOX = { theme: "light", look: "light", colours: "gruvbox" } as const;

  it("draws the page in those the daemon tells, and remembers them for the next first paint", () => {
    const page = open({});
    page.choice.told(GRUVBOX);
    expect([page.colours(), page.drawn(), page.asked()]).toEqual([
      ["gruvbox", "gruvbox"],
      ["light", "light"],
      [],
    ]);
  });

  it("draws those chosen at once, and says how many terminals kept their old ones", async () => {
    const page = open({}, () => kept(2));
    page.choice.chooseColours("gruvbox");
    const seen = [page.colours(), page.choice.outcome()];
    await settle();
    seen.push(page.colours(), page.choice.outcome());
    expect([seen, page.asked()]).toEqual([
      [["gruvbox", "gruvbox"], null, ["gruvbox", "gruvbox"], { kept: 2, older: 0 }],
      [colours("gruvbox")],
    ]);
  });

  it("goes back to the daemon's if it fails, and leaves light and dark as they are", async () => {
    const page = open({}, refused);
    page.choice.told({ ...GRUVBOX, theme: "dark", look: "dark" });
    page.choice.chooseColours("bazhen");
    await settle();
    expect([page.colours(), page.drawn(), page.choice.outcome()]).toEqual([
      ["gruvbox", "gruvbox"],
      ["dark", "dark"],
      { error: new Error("shut") },
    ]);
  });

  it("is asked for beside a choice of light or dark still under way, and both stand", async () => {
    const answer = Promise.withResolvers();
    const page = open(
      {},
      () => answer.promise,
      () => kept(0),
    );
    page.choice.choose("dark");
    page.choice.chooseColours("gruvbox");
    page.choice.told({ ...GRUVBOX, theme: "light" });
    answer.resolve(kept(0));
    page.choice.told({ ...GRUVBOX, theme: "dark", look: "dark" });
    await settle();
    expect([page.asked(), page.drawn(), page.colours()]).toEqual([
      [theme("dark"), colours("gruvbox")],
      ["dark", "dark"],
      ["gruvbox", "gruvbox"],
    ]);
  });
});

describe("the look of terminals under the system's theme", () => {
  it("is this page's once it is used, asked for only where it differs", async () => {
    const page = open({ device: "dark" }, () => kept(0));
    page.choice.used();
    page.choice.told({ theme: "system", look: "dark", colours: "bazhen" });
    page.choice.used();
    const same = page.asked();
    page.choice.told({ theme: "system", look: "light", colours: "bazhen" });
    page.choice.used();
    page.choice.used();
    await settle();
    expect([same, page.asked()]).toEqual([[], [look("dark")]]);
  });

  it("stays the one chosen however the page is used, while one is chosen", () => {
    const page = open({ device: "dark" });
    page.choice.told({ theme: "light", look: "light", colours: "bazhen" });
    page.choice.used();
    expect(page.asked()).toEqual([]);
  });

  it("is the page's that chose the system's", async () => {
    const page = open({ stored: "dark" }, () => kept(0));
    page.choice.choose("system");
    await settle();
    expect(page.asked()).toEqual([theme("system"), look("light")]);
  });

  it("is asked for again at the next use a while after asking failed, and not before", async () => {
    vi.useFakeTimers();
    const page = open({ device: "dark" }, refused, () => kept(0));
    page.choice.told({ theme: "system", look: "light", colours: "bazhen" });
    page.choice.used();
    await vi.advanceTimersByTimeAsync(4999);
    page.choice.used();
    const soon = page.asked();
    await vi.advanceTimersByTimeAsync(1);
    page.choice.used();
    expect([soon, page.asked(), page.logged.length]).toEqual([
      [look("dark")],
      [look("dark"), look("dark")],
      1,
    ]);
  });
});
