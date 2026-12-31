import { describe, expect, it } from "vitest";
import {
  ANSWERS_MS,
  REST_MS,
  SHORT_REST_MS,
  type Searched,
  type Step,
  finding,
} from "./finding.ts";

/** Lets what was promised come about. */
const settled = () => new Promise((done) => setTimeout(done));

/** A page to search, with what was done to it, and a clock that goes on by hand. */
function open({ looks = () => Promise.resolve() }: { looks?: () => Promise<unknown> } = {}) {
  const done: string[] = [];
  let now = 0;
  let requests = 0;
  const timers = new Set<{ readonly at: number; readonly run: () => void }>();
  const page: Searched = {
    look() {
      done.push("look");
      return looks();
    },
    looked: () => void done.push("looked"),
    find(words: string, step: Step) {
      done.push(`${step} ${words}`);
      return ++requests;
    },
    clear: () => void done.push("clear"),
    say: (count) => void done.push(`says ${count}`),
    after(ms, run) {
      const timer = { at: now + ms, run };
      timers.add(timer);
      return () => void timers.delete(timer);
    },
  };
  const search = finding(page);
  const wait = async (ms: number) => {
    now += ms;
    for (const timer of [...timers].filter(({ at }) => at <= now)) {
      timers.delete(timer);
      timer.run();
    }
    await settled();
  };
  const answer = async (matches: number, at = 1, requestId = requests, finalUpdate = true) => {
    search.found({ requestId, matches, activeMatchOrdinal: at, finalUpdate });
    await settled();
  };
  /** Types `words` and has the page answer that search. */
  const looked = async (words: string, matches: number) => {
    search.typed(words);
    await wait(REST_MS);
    await answer(matches);
    done.length = 0;
  };
  return { search, done, wait, answer, looked };
}

describe("finding words in a page", () => {
  it("searches once the typing rests, once for a word, with all but the document out meanwhile", async () => {
    const { search, done, wait, answer } = open();
    for (const words of ["c", "ca", "car"]) {
      search.typed(words);
      await wait(SHORT_REST_MS - 1);
    }
    search.typed("cart");
    await wait(REST_MS - 1);
    expect(done).toEqual([]);
    await wait(1);
    expect(done).toEqual(["look", "new cart"]);
    await answer(9);
    expect(done.slice(2)).toEqual(["says 1 of 9", "looked"]);
  });

  it("goes on from match to match, both ways, and says None where there is none", async () => {
    const { search, done, answer, looked } = open();
    await looked("cart", 9);
    search.step("next");
    await settled();
    await answer(9, 2);
    search.step("previous");
    await settled();
    await answer(0, 0);
    expect(done.filter((one) => !one.startsWith("look"))).toEqual([
      "next cart",
      "says 2 of 9",
      "previous cart",
      "says None",
    ]);
  });

  it("goes on to the first match by itself where the search finds some and is at none", async () => {
    const { search, done, wait, answer } = open();
    search.typed("cart");
    await wait(REST_MS);
    await answer(2, 0);
    await answer(2, 1);
    expect(done).toEqual(["look", "new cart", "next cart", "says 1 of 2", "looked"]);
  });

  it("goes on by itself once and no more, though the search stays at none", async () => {
    const { search, done, wait, answer } = open();
    search.typed("cart");
    await wait(REST_MS);
    await answer(2, 0);
    await answer(2, 0);
    expect(done).toEqual(["look", "new cart", "next cart", "says 0 of 2", "looked"]);
  });

  it("leaves going on to the person who typed on, or pressed Enter, meanwhile", async () => {
    const typing = open();
    typing.search.typed("cart");
    await typing.wait(REST_MS);
    typing.search.typed("carts");
    await typing.answer(2, 0);
    expect(typing.done).toEqual(["look", "new cart", "looked"]);

    const pressing = open();
    pressing.search.typed("cart");
    await pressing.wait(REST_MS);
    pressing.search.step("next");
    await pressing.answer(2, 0);
    await pressing.answer(2, 1);
    const [first, second] = [
      ["look", "new cart", "looked"],
      ["look", "next cart"],
    ];
    expect(pressing.done).toEqual([...first, ...second, "says 1 of 2", "looked"]);
  });

  it("searches at once on Enter, though the typing hasn't rested, and not a second time after it", async () => {
    const { search, done, wait, answer } = open();
    search.typed("cart");
    search.step("next");
    await settled();
    await answer(2);
    await wait(REST_MS);
    expect(done).toEqual(["look", "new cart", "says 1 of 2", "looked"]);
  });

  it("says nothing of a search for words that changed meanwhile, and looks for the new ones next", async () => {
    const { search, done, wait, answer } = open();
    search.typed("car");
    await wait(SHORT_REST_MS);
    search.typed("cart");
    await wait(REST_MS);
    await answer(12);
    expect(done).toEqual(["look", "new car", "looked", "look", "new cart"]);
    await answer(9);
    expect(done).toContain("says 1 of 9");
  });

  it("does only the last of several steps asked for during a search", async () => {
    const { search, done, answer, looked } = open();
    await looked("cart", 9);
    for (const step of ["next", "next", "next", "previous"] as const) search.step(step);
    await settled();
    await answer(9, 2);
    await answer(9, 1);
    expect(done.filter((one) => one.endsWith("cart"))).toEqual(["next cart", "previous cart"]);
  });

  it("leaves an answer to an earlier search, and one that isn't the last word", async () => {
    const { search, done, answer, looked } = open();
    await looked("cart", 9);
    search.step("next");
    await settled();
    await answer(5, 4, 1);
    await answer(3, 2, 2, false);
    expect(done).toEqual(["look", "next cart"]);
    await answer(9, 2);
    expect(done).toContain("says 2 of 9");
  });

  it("lets the window back where a search is never answered, and can search again", async () => {
    const { search, done, wait, answer } = open();
    search.typed("cart");
    await wait(REST_MS);
    await wait(ANSWERS_MS);
    expect(done).toEqual(["look", "new cart", "says ", "looked"]);
    search.step("next");
    await settled();
    await answer(9, 2);
    expect(done).toContain("says 2 of 9");
  });

  it.each([
    ["never answers", ANSWERS_MS, () => new Promise(() => undefined)],
    ["has gone", 0, () => Promise.reject(new Error("gone"))],
  ])("searches, and lets the window back, though the page %s", async (_how, ms, looks) => {
    const { search, done, wait, answer } = open({ looks });
    search.typed("cart");
    await wait(REST_MS);
    await wait(ms);
    await answer(3);
    expect(done).toEqual(["look", "new cart", "says 1 of 3", "looked"]);
  });

  it("takes the marks off once the bar is empty, and lets the window back as it closes in a search", async () => {
    const { search, done, answer, looked } = open();
    await looked("cart", 9);
    search.typed("");
    expect(done).toEqual(["clear", "says "]);
    search.typed("card");
    search.step("next");
    await settled();
    done.length = 0;
    search.ended();
    expect(done).toEqual(["clear", "says ", "looked"]);
    await answer(4);
    expect(done).not.toContain("says 1 of 4");
  });

  it("doesn't wait for a search that was cleared, which is never answered", async () => {
    const { search, done, wait } = open();
    search.typed("cart");
    await wait(REST_MS);
    search.ended();
    await settled();
    done.length = 0;
    search.step("next");
    await settled();
    expect(done).toEqual(["look", "new cart"]);
  });

  it("looks anew on Enter for what a bar opened again still holds", async () => {
    const { search, done, looked } = open();
    await looked("cart", 9);
    search.ended();
    done.length = 0;
    search.step("next");
    await settled();
    expect(done).toEqual(["look", "new cart"]);
  });
});
