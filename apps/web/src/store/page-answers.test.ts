import { describe, expect, it } from "vitest";
import type { Unpaired } from "../client/pass.ts";
import { MOST_PAGES, MOST_SENT, PAGE_ANSWERS_KEY, createPageAnswers } from "./page-answers.ts";

/** A device whose storage has room for `room` characters, and whose browser can be cut off. */
function device(room = Infinity) {
  const items = new Map<string, string>();
  const refusals = new Set<(why: Unpaired) => void>();
  const open = () =>
    createPageAnswers(
      {
        read: (key) => items.get(key) ?? null,
        write(key, value) {
          if (value === null) items.delete(key);
          else if (value.length <= room) items.set(key, value);
        },
      },
      { addEventListener: () => undefined },
      {
        onUnpaired: (listener) => {
          refusals.add(listener);
          return () => refusals.delete(listener);
        },
      },
    );
  const cutOff = () => {
    for (const tell of refusals) tell("removed");
  };
  return { items, open, cutOff };
}

type Store = ReturnType<ReturnType<typeof device>["open"]>;

/** What `page` is answered with, and what was sent of it. */
const all = (store: Store, page = "a.html") => {
  const { given, sent } = store.of(page);
  return { given: Object.fromEntries(given), sent: Object.fromEntries(sent) };
};
const YES = { question: "Q", shown: "s1", pick: "Yes", words: "soon" };

describe("the answers to a page's decisions", () => {
  it("are there again once the page is opened anew, each page's apart", () => {
    const { open } = device();
    const store = open();
    store.give("a.html", "Q", { shown: "s1", pick: "Yes" });
    store.give("a.html", "Q", { shown: "s1", words: "soon" });
    store.give("a.html", "__proto__", { shown: "s1", words: "own" });
    store.give("b.html", "Q", { shown: "s1", pick: "No" });
    const { given } = open().of("a.html");
    expect([...given]).toEqual([
      ["Q", { pick: "Yes", words: "soon", shown: "s1" }],
      ["__proto__", { pick: null, words: "own", shown: "s1" }],
    ]);
    expect(all(open(), "b.html").given).toEqual({ Q: { pick: "No", words: "", shown: "s1" } });
  });

  it("leave nothing stored once each is taken back", () => {
    const { items, open } = device();
    const store = open();
    store.give("a.html", "Q", { shown: "s1", pick: "Yes" });
    expect(items.has(PAGE_ANSWERS_KEY)).toBe(true);
    store.give("a.html", "Q", { pick: null });
    expect([all(store), items.size]).toEqual([{ given: {}, sent: {} }, 0]);
  });

  it("give way to what was sent, where and when", () => {
    const { open } = device();
    const store = open();
    store.give("a.html", "Q", { shown: "s1", pick: "Yes", words: "soon" });
    store.land("a.html", [YES], "@LK-1", 7);
    const sent = { shown: "s1", pick: "Yes", words: "soon", to: "@LK-1", at: 7 };
    expect(all(open())).toEqual({ given: {}, sent: { Q: sent } });
  });

  it("are known to be there where they came from elsewhere, and not what they were", () => {
    const { open } = device();
    const store = open();
    store.give("a.html", "R", { shown: "s2", pick: "No" });
    store.note("a.html", [{ question: "Q", shown: "s1" }]);
    const sent = { Q: { shown: "s1", pick: null, words: "", to: null, at: null } };
    expect(all(open())).toEqual({ given: { R: { shown: "s2", pick: "No", words: "" } }, sent });
  });

  it("are known to be there also where as many other pages as are kept have answers unsent", () => {
    const store = device().open();
    for (let n = 0; n < MOST_PAGES; n += 1) {
      store.give(`${n}.html`, "Q", { shown: "s1", pick: "Yes" });
    }
    store.note("a.html", [{ question: "Q", shown: "s1" }]);
    expect(Object.keys(all(store).sent)).toEqual(["Q"]);
  });

  it("take little room once they are sent, however long they were", () => {
    const store = device().open();
    const words = "😀".repeat(MOST_SENT + 1);
    store.give("a.html", "Q", { shown: "s1", words });
    store.land("a.html", [{ ...YES, pick: null, words }], "@LK-1", 7);
    const kept = store.of("a.html");
    expect([kept.given.size, kept.sent.get("Q")?.words]).toEqual([0, "😀".repeat(MOST_SENT)]);
  });

  it("stay where they were changed while they were on their way", () => {
    const store = device().open();
    store.give("a.html", "Q", { shown: "s1", pick: "Yes", words: "soon, or later" });
    store.land("a.html", [YES], "@LK-1", 7);
    expect(all(store).given).toEqual({ Q: { pick: "Yes", words: "soon, or later", shown: "s1" } });
  });

  it("stay where they were given to what the decision became meanwhile", () => {
    const store = device().open();
    store.give("a.html", "Q", { pick: "Yes", words: "soon", shown: "s2" });
    store.land("a.html", [YES], "@LK-1", 7);
    expect(all(store).given).toEqual({ Q: { pick: "Yes", words: "soon", shown: "s2" } });
  });

  it("are never dropped for a newer page's, though what was sent long ago is", () => {
    const store = device().open();
    store.give("words.html", "Q", { shown: "s1", words: "not sent" });
    for (let n = 0; n <= MOST_PAGES; n += 1) store.land(`${n}.html`, [YES], "@LK-1", n);
    const isSent = [0, 1, 2, MOST_PAGES].map((n) => store.of(`${n}.html`).sent.has("Q"));
    expect([all(store, "words.html").given, isSent]).toEqual([
      { Q: { pick: null, words: "not sent", shown: "s1" } },
      [false, false, true, true],
    ]);
  });

  it("go with a browser that is cut off, and say so where the device has no room", () => {
    const full = device(10).open();
    full.give("a.html", "Q", { shown: "s1", words: "long enough" });
    const { items, open, cutOff } = device();
    const store = open();
    store.give("a.html", "Q", { shown: "s1", words: "secret" });
    cutOff();
    expect([full.isKept("a.html"), store.isKept("a.html"), all(store).given, items.size]).toEqual([
      false,
      true,
      {},
      0,
    ]);
  });

  it.each([
    "{",
    "[]",
    '{"a.html":7}',
    '{"a.html":{"given":[7,["Q"],["Q",{"pick":3,"words":""}]],"sent":[["Q",{"shown":"s"}]]}}',
  ])("are none where what is stored can't be read: %s", (stored) => {
    const { items, open } = device();
    open().give("a.html", "Q", { shown: "s1", pick: "Yes" });
    items.set(PAGE_ANSWERS_KEY, stored);
    const store = open();
    store.give("a.html", "R", { shown: "s1", pick: "No" });
    expect(all(store)).toEqual({ given: { R: { pick: "No", words: "", shown: "s1" } }, sent: {} });
  });
});
