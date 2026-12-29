import { describe, expect, it } from "vitest";
import { type Chart, type Means, type Outcome, openDrawer } from "./closed.ts";
import { type Ask, MOST_PICTURE, MOST_TEXT, READY } from "./drawing-says.ts";
import { BROKEN } from "./relay.ts";

const chart = (text = "pie"): Chart => ({ text, light: {}, dark: {}, room: null });
const SVG = '<svg xmlns="http://www.w3.org/2000/svg"><g/></svg>';
const drawn = {
  is: "drawn",
  light: SVG,
  dark: SVG,
  width: 9,
  height: 8,
  written: 9,
  kind: "pie",
  words: "a",
};

/** What a worker does with a chart: answers, says something else, or never answers. */
type Does = (ask: Ask) => unknown;
const NEVER = Symbol("never");
const answers: Does = ({ id }) => ({ ...drawn, id });
/** One that does as `does` says with the chart `text`, and draws any other. */
const but =
  (text: string, does: Does): Does =>
  (ask) =>
    ask.text === text ? does(ask) : answers(ask);
const large: Does = ({ id }) => ({ is: "too-large", id });
/** One that breaks at the `nth` chart it is asked for, and draws any other. */
const breaksAt = (nth: number): Does => {
  let count = 0;
  return (ask) => {
    count += 1;
    return count === nth ? BROKEN : answers(ask);
  };
};
const nobody = () => {};

interface Clocked {
  /** What the worker says as it starts. */
  readonly ready?: unknown;
  /** How long each chart takes, and the library to come. */
  readonly takes?: number;
  readonly loads?: number;
}

/** A page's drawer whose worker does as `does` says, on a clock the test moves. */
function page(does: Does, { ready = READY, takes = 0, loads = 0 }: Clocked = {}) {
  const seen = { opened: 0, closed: 0, asked: [] as string[] };
  let time = 0;
  let due: { at: number; go: () => void } | null = null;
  let say: (said: unknown) => void = nobody;
  const tell = (said: unknown) => {
    if (said !== NEVER) {
      queueMicrotask(() => say(said));
      return;
    }
    // Nothing comes, so the time that is waited passes.
    queueMicrotask(() => {
      time = due?.at ?? time;
      due?.go();
    });
  };
  const means: Means = {
    library: () => {
      time += loads;
      return Promise.resolve("library");
    },
    open: (heard) => {
      seen.opened += 1;
      say = heard;
      return Promise.resolve({
        say: (told) => {
          if ("library" in told) return tell(ready);
          seen.asked.push(told.text);
          time += takes;
          return tell(does(told));
        },
        close: () => (seen.closed += 1),
      });
    },
    now: () => time,
    after: (ms, go) => {
      due = { at: time + ms, go };
      return () => (due = null);
    },
  };
  return { drawer: openDrawer(means), seen, means, says: (said: unknown) => say(said) };
}

const kinds = (outcomes: readonly Outcome[]) => outcomes.map(({ is }) => is);
/** What comes of `texts`, asked for at once. */
const all = async ({ drawer }: ReturnType<typeof page>, ...texts: string[]) =>
  kinds(await Promise.all(texts.map((text) => drawer.draw(chart(text)))));

describe("a page's charts", () => {
  it("are drawn one after another in one place, which goes with the page", async () => {
    const one = page(answers);
    expect(await all(one, "a", "b", "c")).toEqual(["drawn", "drawn", "drawn"]);
    expect(one.seen).toEqual({ opened: 1, closed: 0, asked: ["a", "b", "c"] });
    one.drawer.close();
    expect([one.seen.closed, await all(one, "d")]).toEqual([1, ["unavailable"]]);
  });

  it("open no place while there is none", () => {
    expect(page(answers).seen.opened).toBe(0);
  });

  it("have the place taken away from one that takes too long, and the next drawn in a new one", async () => {
    const one = page(but("loop", () => NEVER));
    expect(await all(one, "a", "loop", "b")).toEqual(["drawn", "stopped", "drawn"]);
    expect([one.seen.opened, one.seen.closed]).toEqual([2, 1]);
    const alone = page(() => NEVER);
    await all(alone, "loop");
    expect(alone.means.now()).toBe(4_000);
  });

  it("are asked for once more, in a new place, where the one before broke its worker", async () => {
    const one = page(breaksAt(2));
    expect(await all(one, "a", "b", "c")).toEqual(["drawn", "drawn", "drawn"]);
    expect([one.seen.asked, one.seen.opened]).toEqual([["a", "b", "b", "c"], 2]);
  });

  it("have the time of one that broke counted, though it is asked for again", async () => {
    const one = page(breaksAt(2), { takes: 5_000 });
    expect(await all(one, "a", "b")).toEqual(["drawn", "too-many"]);
  });

  it("are asked for twice at most", async () => {
    const one = page(but("breaks", () => BROKEN));
    expect(await all(one, "a", "breaks", "b")).toEqual(["drawn", "failed", "drawn"]);
    expect(one.seen.asked).toEqual(["a", "breaks", "breaks", "b"]);
  });

  it("have a mistake, and one too large, told as they are, in the same place", async () => {
    const mistake = { is: "mistake", message: "Expected a line", line: 3 };
    const one = page(large);
    const bad = page(({ id }) => ({ ...mistake, id }));
    expect([await bad.drawer.draw(chart()), await one.drawer.draw(chart())]).toEqual([
      mistake,
      { is: "too-large" },
    ]);
    expect([bad.seen.closed, one.seen.closed]).toEqual([0, 0]);
  });

  it.each<[string, unknown]>([
    ["the frame's word that the worker broke", BROKEN],
    ["no answer", 7],
    ["an answer of another kind", { is: "script" }],
    ["a picture that isn't plain", { ...drawn, dark: SVG.replace("<g/>", "<script/>") }],
    ["a picture with no size", { ...drawn, width: Number.NaN }],
    ["a picture with a size below nothing", { ...drawn, height: -1 }],
    ["a size that isn't a number", { ...drawn, height: "8" }],
    ["a size without end", { ...drawn, width: 1_000_001 }],
    ["no width as it is written", { ...drawn, written: null }],
    ["words without end", { ...drawn, words: "a".repeat(301) }],
    ["a kind without end", { ...drawn, kind: "a".repeat(301) }],
    ["a kind that isn't a word", { ...drawn, kind: null }],
    ["a mistake in no line", { is: "mistake", message: "a", line: "3" }],
    ["a mistake without words", { is: "mistake", line: 3 }],
    ["a mistake without end", { is: "mistake", message: "a".repeat(301), line: 3 }],
  ])("have the place taken away from one that answers with %s", async (_, said) => {
    const one = page(but("odd", () => said));
    expect(await all(one, "odd", "a")).toEqual(["failed", "drawn"]);
    expect([one.seen.opened, one.seen.closed]).toEqual([2, 1]);
  });

  it("have nothing asked of a place that said something unasked", async () => {
    const one = page(answers);
    await all(one, "a");
    one.says(BROKEN);
    expect([one.seen.closed, await all(one, "b"), one.seen.opened]).toEqual([1, ["drawn"], 2]);
  });

  it("aren't tried over the most characters, nor shown over the longest picture", async () => {
    const long = `${SVG.slice(0, -"</svg>".length)}${" ".repeat(MOST_PICTURE)}</svg>`;
    const one = page(({ id }) => ({ ...drawn, id, dark: long }));
    expect(await all(one, "a".repeat(MOST_TEXT + 1))).toEqual(["too-large"]);
    expect(one.seen.opened).toBe(0);
    expect(await all(one, "a".repeat(MOST_TEXT))).toEqual(["too-large"]);
  });

  it("are 50 at most", async () => {
    const outcomes = await all(page(answers), ...Array.from({ length: 52 }, () => "a"));
    expect([outcomes.lastIndexOf("drawn"), outcomes.slice(50)]).toEqual([
      49,
      ["too-many", "too-many"],
    ]);
  });

  it("aren't begun once the page has had 10 seconds", async () => {
    const slow = page(answers, { takes: 2_500 });
    expect(await all(slow, "a", "b", "c", "d", "e")).toEqual([
      "drawn",
      "drawn",
      "drawn",
      "drawn",
      "too-many",
    ]);
    const loops = page(() => NEVER);
    expect(await all(loops, "a", "b", "c", "d")).toEqual([
      "stopped",
      "stopped",
      "stopped",
      "too-many",
    ]);
  });

  it("lose none of their time to a slow line", async () => {
    const one = page(answers, { loads: 60_000 });
    expect(await all(one, "a", "b")).toEqual(["drawn", "drawn"]);
  });

  it.each<[string, unknown]>([
    ["is refused", BROKEN],
    ["never comes up", NEVER],
  ])("are all left as text where the worker %s, tried once", async (_, ready) => {
    const one = page(answers, { ready });
    expect(await all(one, "a", "b")).toEqual(["unavailable", "unavailable"]);
    expect([one.seen.opened, one.seen.closed]).toEqual([1, 1]);
  });

  it("wait 10 seconds for a worker that never comes up", async () => {
    const one = page(answers, { ready: NEVER });
    await all(one, "a");
    expect(one.means.now()).toBe(10_000);
  });

  it("are left as text where the library can't be had, with no place opened", async () => {
    const { means, seen } = page(answers);
    const drawer = openDrawer({ ...means, library: () => Promise.reject(new Error("away")) });
    expect([await drawer.draw(chart()), seen.opened]).toEqual([{ is: "unavailable" }, 0]);
  });

  it("are over at once as the page goes while one is drawn", async () => {
    const { means, seen } = page(() => NEVER);
    let loads = 0;
    const library = () => {
      loads += 1;
      return means.library();
    };
    const drawer = openDrawer({ ...means, library, after: () => nobody });
    const outcomes = Promise.all([drawer.draw(chart()), drawer.draw(chart())]);
    await expect.poll(() => seen.asked).toEqual(["pie"]);
    drawer.close();
    expect([kinds(await outcomes), seen.closed]).toEqual([["failed", "unavailable"], 1]);
    expect(loads).toBe(1);
  });

  it("have their place taken away, and nothing told to it, as the page goes while it opens", async () => {
    const said: unknown[] = [];
    let closed = 0;
    let loads = 0;
    let opens: () => void = nobody;
    const { means } = page(answers);
    const drawer = openDrawer({
      ...means,
      library: () => {
        loads += 1;
        return Promise.resolve("library");
      },
      open: () =>
        new Promise((done) => {
          opens = () => done({ say: (told) => said.push(told), close: () => (closed += 1) });
        }),
    });
    const outcomes = Promise.all([drawer.draw(chart()), drawer.draw(chart())]);
    await expect.poll(() => opens).not.toBe(nobody);
    drawer.close();
    opens();
    expect(kinds(await outcomes)).toEqual(["unavailable", "unavailable"]);
    expect([said, closed, loads]).toEqual([[], 1, 1]);
  });
});
