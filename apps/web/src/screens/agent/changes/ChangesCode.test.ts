// @vitest-environment happy-dom
import { act, createRef } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { buttons, clear, draw } from "../page.fixture.ts";
import {
  LARK,
  LARK_WEB,
  UNSHOWN,
  changedFile,
  changesOf,
  repositoryOf,
} from "./changes.fixture.ts";
import { ChangesCode, type ChangesCodeHandle } from "./ChangesCode.tsx";
import { type FileRow, rowsOf } from "./files.ts";

/** How tall every head is here. */
const HEAD = 81;

/** Tells of a head once it is drawn, as a browser does; nothing else here has a size to tell. */
class HeadsObserver {
  readonly #tell: () => void;
  constructor(tell: () => void) {
    this.#tell = tell;
  }
  observe(element: Element) {
    if (element.matches(".changes-file")) setTimeout(this.#tell);
  }
  unobserve() {}
  disconnect() {}
}

// Nothing is laid out here, and only what is in view is drawn: what scrolls is a window's size.
const isScroller = (element: HTMLElement) => element.matches(".changes-code");
beforeEach(() => {
  vi.stubGlobal("ResizeObserver", HeadsObserver);
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockImplementation(function height(
    this: HTMLElement,
  ) {
    return isScroller(this) ? 4000 : 0;
  });
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function box(
    this: HTMLElement,
  ) {
    if (this.matches(".changes-file")) return new DOMRect(0, 0, 1000, HEAD);
    return isScroller(this) ? new DOMRect(0, 0, 1000, 4000) : new DOMRect();
  });
});

afterEach(() => {
  clear();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

const drawn = () => act(() => new Promise((wake) => setTimeout(wake, 50)));

/** What each file's head says. */
const heads = (box: Element) =>
  [...box.querySelectorAll(".changes-file")].map((head) => head.textContent);

/** The changed lines the page shows, each file's in a shadow root of its own. */
const lines = (box: Element) =>
  [...box.querySelectorAll("diffs-container")].flatMap((file) =>
    [...(file.shadowRoot?.querySelectorAll("[data-content] [data-line-type^=change]") ?? [])].map(
      (line) => line.textContent.trimEnd(),
    ),
  );

/** The elements the lines hold but for the library's own, which are all of these. */
const strangers = (box: Element) =>
  [...box.querySelectorAll("diffs-container")].flatMap((file) =>
    [...(file.shadowRoot?.querySelectorAll("[data-content] :not(div, span, br)") ?? [])].map(
      (element) => element.localName,
    ),
  );

/** How far the lines are scrolled, and how far they can be. */
const scrolled = (box: Element) => {
  const list = box.querySelector<HTMLElement>(".changes-code > div");
  const height = Number.parseInt(list?.style.height ?? "", 10);
  return { top: box.querySelector(".changes-code")?.scrollTop, end: height - 4000 };
};

/** Whether the first file's words have colours. */
const coloured = (box: Element) =>
  box.querySelector("diffs-container")?.shadowRoot?.querySelector("[data-line] span[style]") !=
  null;

/** Whether they have at the moment the lines are no longer busy. */
const atRest = (box: Element) =>
  new Promise<boolean>((resolve) => {
    const shown = box.querySelector(".changes-code");
    const observer = new MutationObserver(() => {
      if (shown?.hasAttribute("aria-busy") === false) resolve(coloured(box));
    });
    if (shown !== null) observer.observe(shown, { attributeFilter: ["aria-busy"] });
  });

async function code(rows: readonly FileRow[]) {
  const read: (string | null)[] = [];
  const ref = createRef<ChangesCodeHandle>();
  const { box, again } = draw(ChangesCode, {
    rows,
    onRead: (id: string | null) => read.push(id),
    ref,
  });
  await drawn();
  return { box, read, ref, again };
}

/** A file whose one line is `text`. */
const rowsSaying = (text: string) =>
  rowsOf(changesOf(repositoryOf("lark", [changedFile("a.txt", [["+", text]])])));
const LOCK = changesOf(repositoryOf("lark", UNSHOWN.files.slice(0, 1)));

describe("ChangesCode", () => {
  it("says on each file's head what became of it, and what stands for lines that don't show", async () => {
    const { box } = await code(rowsOf(changesOf(UNSHOWN)));
    expect(heads(box)).toEqual([
      "Cargo.lock+1 lines added −1 lines removedA lock fileShow",
      "crates/merge/fixtures/history.json+48,210 lines added Too large to show",
      "docs/merge.png Not text",
      "docs/merging.mdwas docs/merge-steps.md Only its name changed",
      "crates/merge/src/old.rsDeleted −1 lines removed",
    ]);
  });

  it("names a repository over its first file, where there are several", async () => {
    const one = changedFile("README.md");
    const { box } = await code(
      rowsOf(changesOf(repositoryOf("a", [one, changedFile("b.md")]), repositoryOf("c", [one]))),
    );
    expect(heads(box)).toEqual([
      "a 2 files +2 lines added README.md+1 lines added ",
      "b.md+1 lines added ",
      "c 1 file +1 lines added README.md+1 lines added ",
    ]);
  });

  it("shows a lock file's lines once asked, and hides them again", async () => {
    const { box } = await code(rowsOf(LOCK));
    const seen = [lines(box)];
    for (const name of ["Show the lines of Cargo.lock", "Hide the lines of Cargo.lock"]) {
      const button = buttons().find((of) => of.getAttribute("aria-label") === name);
      act(() => button?.click());
      await drawn();
      seen.push(lines(box));
    }
    expect(seen).toEqual([[], ['version = "0.4.1"', 'version = "0.4.2"'], []]);
  });

  it("draws what changed since, once it is read again", async () => {
    const { box, ref, again } = await code(rowsSaying("one"));
    const before = lines(box);
    again({ rows: rowsSaying("two"), onRead: () => 0, ref });
    await drawn();
    expect([before, lines(box)]).toEqual([["one"], ["two"]]);
  });

  it("tells which file is being read as it is gone to", async () => {
    const rows = rowsOf(changesOf(LARK, LARK_WEB));
    const { read, ref } = await code(rows);
    const ids = rows.map(({ id }) => id);
    act(() => ids.forEach((id) => ref.current?.goTo(id)));
    expect(read).toEqual(ids);
  });

  it("places each file after what the heads before it take", async () => {
    const pictures = ["a.png", "b.png", "c.png"].map(
      (path) => ({ path, change: "added" }) as const,
    );
    const { box } = await code(rowsOf(changesOf(repositoryOf("lark", pictures))));
    const list = box.querySelector<HTMLElement>(".changes-code > div");
    expect(list?.style.height).toBe(`${3 * HEAD}px`);
  });

  it("reads the last file once gone to, past heads that weren't drawn before", async () => {
    const pictures = Array.from({ length: 300 }, (_, i) => ({
      path: `${i}.png`,
      change: "added" as const,
    }));
    const rows = rowsOf(changesOf(repositoryOf("lark", pictures)));
    const { box, read, ref } = await code(rows);
    const [last] = rows.slice(-1).map(({ id }) => id);
    act(() => ref.current?.goTo(String(last)));
    await drawn();
    await drawn();
    const { top, end } = scrolled(box);
    expect([read.at(-1), top]).toEqual([last, end]);
  });

  it("shows a changed line that holds HTML as text, and makes no element of it", async () => {
    const written = [
      '<img src="x" onerror="alert(1)"><script>alert(2)</script>',
      "</span></div></template><b>bold</b>",
      "&lt;i&gt; &amp;",
    ];
    const page = changedFile(
      "page.html",
      written.map((line) => ["+", line] as const),
    );
    const { box } = draw(ChangesCode, { rows: rowsOf(changesOf(repositoryOf("lark", [page]))) });
    const isColoured = await atRest(box);
    expect([isColoured, lines(box), strangers(box)]).toEqual([true, written, []]);
  });

  it("is busy until its words have their colours", async () => {
    // In a language no other test here has loaded.
    const python = repositoryOf("lark", [changedFile("retry.py", [["+", "return wait(3)"]])]);
    const { box } = draw(ChangesCode, { rows: rowsOf(changesOf(python)) });
    const busy = box.querySelector(".changes-code")?.getAttribute("aria-busy");
    expect([busy, await atRest(box)]).toEqual(["true", true]);
  });

  it("can be scrolled by keys, under a name", async () => {
    const { box } = await code(rowsOf(LOCK));
    const scroller = box.querySelector<HTMLElement>(".changes-code");
    expect([scroller?.tabIndex, scroller?.getAttribute("aria-label")]).toEqual([
      0,
      "Changed lines",
    ]);
  });
});
