// @vitest-environment happy-dom
import { type Ref, act, createElement, createRef } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useComments } from "../../../subjects/comments.ts";
import { fakeSubjects } from "../../../subjects/subjects.fixture.ts";
import { buttons, clear, draw } from "../page.fixture.ts";
import {
  LARK,
  LARK_WEB,
  UNSHOWN,
  changedFile,
  changesOf,
  repositoryOf,
} from "./changes.fixture.ts";
import { SENT_TO, inApp as panelIn } from "./comments.fixture.ts";
import { ChangesCode, type ChangesCodeHandle } from "./ChangesCode.tsx";
import { ChangesPanel } from "./ChangesPanel.tsx";
import { type FileRow, rowsOf } from "./files.ts";

/** How tall every head is here. */
const HEAD = 81;

/** Tells of a head in the frame it is drawn in, as a browser does; nothing else here has a size to tell. */
class HeadsObserver {
  readonly #tell: () => void;
  constructor(tell: () => void) {
    this.#tell = tell;
  }
  observe(element: Element) {
    if (element.matches(".changes-file")) queueMicrotask(this.#tell);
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

interface ShownProps {
  rows: readonly FileRow[];
  onRead?: (id: string | null) => void;
  ref?: Ref<ChangesCodeHandle>;
}

/** The lines as the panel shows them, with the comments of agent `a`. */
const Lines = (props: ShownProps) => {
  const { comments, draft, act: does } = useComments("a");
  return createElement(ChangesCode, { ...props, comments, draft, act: does });
};

function inApp(subjects = fakeSubjects()) {
  const Shown = (props: ShownProps) =>
    createElement(subjects.Provide, null, createElement(Lines, props));
  return { Shown, kept: () => subjects.stores.comments.of("a") };
}

async function code(rows: readonly FileRow[], subjects = fakeSubjects()) {
  const read: (string | null)[] = [];
  const ref = createRef<ChangesCodeHandle>();
  const { Shown, kept } = inApp(subjects);
  const { box, again } = draw<ShownProps>(Shown, {
    rows,
    onRead: (id: string | null) => read.push(id),
    ref,
  });
  await drawn();
  return { box, read, ref, again, kept };
}

/** A file whose one line is `text`. */
const rowsSaying = (text: string) =>
  rowsOf(changesOf(repositoryOf("lark", [changedFile("a.txt", [["+", text]])])));
const LOCK = changesOf(repositoryOf("lark", UNSHOWN.files.slice(0, 1)));

const CODE: NonNullable<Parameters<typeof changedFile>[1]> = [
  [" ", "for (const one of all) {"],
  ["-", "  old(one);"],
  ["+", "  now(one);"],
  ["+", "  then(one);"],
  [" ", "}"],
];
const rowsWith = (said: typeof CODE, ...others: ReturnType<typeof changedFile>[]) =>
  rowsOf(changesOf(repositoryOf("lark", [changedFile("a.ts", said), ...others])));

/** What is in a file's shadow root and matches `selector`. */
const inFile = (box: Element, selector: string) => [
  ...(box.querySelector("diffs-container")?.shadowRoot?.querySelectorAll<HTMLElement>(selector) ??
    []),
];

const pointer = (kind: string, target: EventTarget | undefined, init: PointerEventInit = {}) =>
  target?.dispatchEvent(
    new PointerEvent(kind, { bubbles: true, composed: true, pointerId: 1, button: 0, ...init }),
  );

/** Whether a mouse event that begins there is left to the browser, which gives focus by it. */
const isLeft = (target: EventTarget | undefined) =>
  target?.dispatchEvent(
    new MouseEvent("mousedown", { bubbles: true, composed: true, cancelable: true }),
  );

/** Presses the number of a file's `row`th line, from 0. */
async function pressNumber(box: Element, row: number, init: PointerEventInit = {}) {
  const number = inFile(box, "[data-column-number]")[row];
  await act(async () => {
    pointer("pointerdown", number, { pointerType: "mouse", ...init });
    pointer("pointerup", document, { pointerType: "mouse", ...init });
  });
  await drawn();
}

/** The element with focus, in whichever root it is. */
function focused(): Element | null {
  const held = document.activeElement;
  return held?.shadowRoot?.activeElement ?? held;
}

async function key(name: string, init: KeyboardEventInit = {}) {
  await act(async () => {
    focused()?.dispatchEvent(
      new KeyboardEvent("keydown", { key: name, bubbles: true, composed: true, ...init }),
    );
  });
  await drawn();
}

async function pressNamed(label: string) {
  act(() =>
    buttons()
      .find((of) => (of.getAttribute("aria-label") ?? of.textContent) === label)
      ?.click(),
  );
  await drawn();
}

/** The lines with a + beside their number, by what they say. */
const offered = (box: Element) => {
  const said = inFile(box, "[data-line]").map((line) => line.textContent.trim());
  return inFile(box, "[data-column-number]").flatMap((number, row) =>
    number.hasAttribute("data-offers-comment") ? [said[row]] : [],
  );
};

const point = (target: EventTarget | undefined, init: PointerEventInit = {}) =>
  pointer("pointermove", target, { pointerType: "mouse", ...init });

const labels = () => buttons().map((of) => of.textContent);

const area = (box: Element) => box.querySelector<HTMLTextAreaElement>(".changes-field textarea");

async function write(box: Element, text: string) {
  act(() => {
    const field = area(box);
    if (field === null) return;
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set?.call(field, text);
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await drawn();
}

/** What each note says, and the slot it is drawn in: its side and line, or line 0 over them all. */
const notes = (box: Element) =>
  [...box.querySelectorAll(".changes-field, .changes-note")].map((note) => [
    note.querySelector("label, .changes-note-text")?.textContent,
    note.parentElement?.slot,
  ]);

const picked = (box: Element) =>
  inFile(box, "[data-line][data-selected-line]").map((line) => line.textContent.trim());

/** The lines of `rows`, with focus on them all. */
async function start(rows = rowsWith(CODE)) {
  const made = await code(rows);
  act(() => made.box.querySelector<HTMLElement>(".changes-code")?.focus());
  return made;
}

const gone = (box: Element) => box.querySelector(".changes-gone")?.textContent;

const nameOf = () => focused()?.getAttribute("aria-label");

describe("commenting", () => {
  it("opens a field under the line whose number is pressed, with focus in it", async () => {
    const { box } = await code(rowsWith(CODE));
    await pressNumber(box, 2);
    expect([notes(box), picked(box), focused() === area(box)]).toEqual([
      [["Comment on line 2", "annotation-additions-2"]],
      ["now(one);"],
      true,
    ]);
  });

  it("opens it only once the press ends, as lines are picked by dragging too", async () => {
    const { box } = await code(rowsWith(CODE));
    const [number] = inFile(box, "[data-column-number]");
    await act(async () => pointer("pointerdown", number, { pointerType: "touch" }));
    await drawn();
    const during = [picked(box), notes(box)];
    await act(async () => pointer("pointerup", document, { pointerType: "touch" }));
    await drawn();
    expect([during, notes(box).length]).toEqual([[["for (const one of all) {"], []], 1]);
  });

  it("lets no mouse event of a touch take focus from the field", async () => {
    const { box } = await code(rowsWith(CODE));
    await pressNumber(box, 0, { pointerType: "touch" });
    // The lines can have moved by then, as another field closed.
    const after = [inFile(box, "[data-column-number]")[1], inFile(box, "[data-line]")[1], box].map(
      isLeft,
    );
    const line = inFile(box, "[data-line]")[1];
    pointer("pointerdown", line, { pointerType: "touch" });
    expect([after, isLeft(line)]).toEqual([[false, false, false], true]);
  });

  it("offers a comment beside the line pointed at, by its code or its number, and no other", async () => {
    const { box } = await code(rowsWith(CODE));
    const seen = [offered(box)];
    for (const target of [inFile(box, "[data-line]")[1], inFile(box, "[data-column-number]")[2]]) {
      point(target);
      seen.push(offered(box));
    }
    inFile(box, "pre")[0]?.dispatchEvent(new PointerEvent("pointerleave"));
    expect([...seen, offered(box)]).toEqual([[], ["old(one);"], ["now(one);"], []]);
  });

  it("offers one beside the line pointed at while the field is open under another", async () => {
    const { box } = await code(rowsWith(CODE));
    await pressNumber(box, 0);
    point(inFile(box, "[data-line]")[3]);
    expect([notes(box).length, offered(box)]).toEqual([1, ["then(one);"]]);
  });

  it("offers one beside the line a finger tapped, and opens no field by that", async () => {
    const { box } = await code(rowsWith(CODE));
    const seen = [1, 3].map((row) => {
      const line = inFile(box, "[data-line]")[row];
      pointer("pointerdown", line, { pointerType: "touch" });
      pointer("pointerup", line, { pointerType: "touch" });
      pointer("click", line, { pointerType: "touch" });
      return offered(box);
    });
    await drawn();
    expect([seen, notes(box)]).toEqual([[["old(one);"], ["then(one);"]], []]);
  });

  it("gathers what is written, and gives focus back to its line", async () => {
    const { box, kept } = await code(rowsWith(CODE));
    await pressNumber(box, 1);
    await write(box, "Why not keep it?");
    await pressNamed("Add comment");
    expect([
      notes(box),
      kept().comments.map(({ at }) => at.quote),
      focused()?.getAttribute("aria-label"),
    ]).toEqual([
      [["Why not keep it?", "annotation-deletions-2"]],
      [["-  old(one);"]],
      "Line 2, removed: old(one);",
    ]);
  });

  it("puts the field under more lines once they are picked with it, words and all", async () => {
    const { box, kept } = await code(rowsWith(CODE));
    await pressNumber(box, 2);
    await write(box, "Both");
    await pressNumber(box, 3, { shiftKey: true });
    expect([notes(box), kept().comments, area(box)?.value]).toEqual([
      [["Comment on lines 2 to 3", "annotation-additions-3"]],
      [],
      "Both",
    ]);
  });

  it("shows half-written words as a comment once other lines are picked", async () => {
    const { box } = await code(rowsWith(CODE));
    await pressNumber(box, 0);
    await write(box, "Which ones?");
    await pressNumber(box, 3);
    expect([new Set(notes(box)), area(box)?.value]).toEqual([
      new Set([
        ["Comment on line 3", "annotation-additions-3"],
        ["Which ones?", "annotation-additions-1"],
      ]),
      "",
    ]);
  });

  it("leaves nothing of a blank field once other lines are picked, or it is cancelled", async () => {
    const { box, kept } = await code(rowsWith(CODE));
    await pressNumber(box, 0);
    await write(box, "  ");
    await pressNumber(box, 3);
    await pressNamed("Cancel");
    expect([notes(box), picked(box), kept()]).toEqual([[], [], { comments: [], draft: null }]);
  });

  it.each([
    ["blank", "", []],
    ["with words", "Why?", [["Why?", "annotation-deletions-2"]]],
  ])("takes an old and a new line of one number for two, the field %s", async (_, words, left) => {
    const { box } = await code(rowsWith(CODE));
    await pressNumber(box, 1);
    await write(box, words);
    await pressNumber(box, 2);
    expect([notes(box), picked(box)]).toEqual([
      [["Comment on line 2", "annotation-additions-2"], ...left],
      ["now(one);"],
    ]);
  });

  it("takes either for itself once both are picked", async () => {
    const { box } = await code(rowsWith(CODE));
    await pressNumber(box, 1);
    await pressNumber(box, 2, { shiftKey: true });
    const both = picked(box);
    await pressNumber(box, 1);
    expect([both, picked(box)]).toEqual([["old(one);", "now(one);"], ["old(one);"]]);
  });

  it("closes a blank field once its one line is pressed again", async () => {
    const { box } = await code(rowsWith(CODE));
    await pressNumber(box, 2);
    await pressNumber(box, 2);
    expect(notes(box)).toEqual([]);
  });

  it("writes a comment anew in its place, and removes one", async () => {
    const { box } = await code(rowsWith(CODE));
    await pressNumber(box, 0);
    await write(box, "Which ones?");
    await pressNamed("Add comment");
    await pressNamed("Edit the comment on line 1");
    const field = [area(box)?.value, focused() === area(box)];
    await write(box, "Which?");
    await pressNamed("Save comment");
    const saved = notes(box);
    await pressNamed("Remove the comment on line 1");
    expect([field, saved, notes(box)]).toEqual([
      ["Which ones?", true],
      [["Which?", "annotation-additions-1"]],
      [],
    ]);
  });

  it("moves a comment with its lines, and puts it over them all once they are gone", async () => {
    const { box, again } = await code(rowsWith(CODE));
    await pressNumber(box, 2);
    await write(box, "Why now?");
    await pressNamed("Add comment");
    again({ rows: rowsWith([["+", "// new"], ...CODE]) });
    await drawn();
    const moved = [notes(box), buttons().map((of) => of.getAttribute("aria-label"))];
    again({ rows: rowsWith([["+", "// all new"]]) });
    await drawn();
    expect([moved, notes(box), box.querySelector(".changes-gone")?.textContent]).toEqual([
      [
        [["Why now?", "annotation-additions-3"]],
        ["Edit the comment on line 3", "Remove the comment on line 3"],
      ],
      [["Why now?", "annotation-additions-0"]],
      "These lines have changed+  now(one);",
    ]);
  });

  it("keeps the field, its words and its focus as the lines above it change", async () => {
    const { box, again, kept } = await code(rowsWith(CODE));
    await pressNumber(box, 2);
    await write(box, "Half a");
    const field = area(box);
    again({ rows: rowsWith([["+", "// new"], ...CODE]) });
    await drawn();
    expect([
      area(box) === field,
      field?.value,
      focused() === field,
      notes(box),
      picked(box),
      kept().draft?.at.first.line,
    ]).toEqual([
      true,
      "Half a",
      true,
      [["Comment on line 3", "annotation-additions-3"]],
      ["now(one);"],
      3,
    ]);
  });

  it.each(["Cancel", "Remove the comment on line 2"])(
    "gives focus to the line on %s",
    async (name) => {
      const { box } = await code(rowsWith(CODE));
      await pressNumber(box, 2);
      await write(box, "Why?");
      await pressNamed("Add comment");
      await pressNamed("Edit the comment on line 2");
      await pressNamed("Save comment");
      await pressNumber(box, 2);
      await pressNamed(name);
      expect(nameOf()).toBe("Line 2, added: now(one);");
    },
  );

  it("claims no change of lines it can't look among", async () => {
    const { box, again } = await code(rowsWith(CODE));
    await pressNumber(box, 2);
    await write(box, "Why?");
    await pressNamed("Add comment");
    again({
      rows: rowsOf(
        changesOf(repositoryOf("lark", [{ path: "a.ts", change: "modified", added: 9 }])),
      ),
    });
    await drawn();
    expect([box.querySelector(".changes-instead")?.textContent, gone(box)]).toEqual([
      "Too large to show",
      "+  now(one);",
    ]);
  });

  it("brings back a half-written comment, its lines and the focus as the lines show again", async () => {
    const subjects = fakeSubjects();
    const { box } = await code(rowsWith(CODE), subjects);
    await pressNumber(box, 2);
    await write(box, "Half a");
    clear();
    const { box: later } = await code(rowsWith(CODE), subjects);
    expect([area(later)?.value, picked(later), focused() === area(later)]).toEqual([
      "Half a",
      ["now(one);"],
      true,
    ]);
  });

  it("takes no focus from elsewhere on the page as it brings one back", async () => {
    const subjects = fakeSubjects();
    const { box } = await code(rowsWith(CODE), subjects);
    await pressNumber(box, 2);
    clear();
    const terminal = document.body.appendChild(document.createElement("textarea"));
    terminal.focus();
    const { box: later } = await code(rowsWith(CODE), subjects);
    expect([area(later) === null, focused() === terminal]).toEqual([false, true]);
  });

  it("shows a lock file's lines for as long as they have a comment", async () => {
    const subjects = fakeSubjects();
    const { box } = await code(rowsOf(LOCK), subjects);
    await pressNamed("Show the lines of Cargo.lock");
    await pressNumber(box, 1);
    await write(box, "Why?");
    await pressNamed("Add comment");
    clear();
    const { box: later } = await code(rowsOf(LOCK), subjects);
    const during = [labels(), lines(later).length];
    await pressNamed("Remove the comment on line 1");
    expect([during, labels(), lines(later)]).toEqual([[["Edit", "Remove"], 2], ["Show"], []]);
  });

  it("shows words and quoted lines that hold HTML as text", async () => {
    const html = '<img src="x" onerror="alert(1)"><b>bold</b>';
    const { box, again } = await code(rowsSaying(html));
    await pressNumber(box, 0);
    await write(box, html);
    await pressNamed("Add comment");
    again({ rows: rowsSaying("other") });
    await drawn();
    expect([
      box.querySelector(".changes-note-text")?.textContent,
      box.querySelector(".changes-gone pre")?.textContent,
      box.querySelectorAll("img, b").length,
    ]).toEqual([html, `+${html}`, 0]);
  });
});

describe("the lines' keys", () => {
  it("go from line to line by the arrows, on into the next file, and stop at the ends", async () => {
    await start(
      rowsWith(
        [
          ["+", "one"],
          ["-", "two"],
        ],
        changedFile("b.ts", [["+", "three"]]),
      ),
    );
    const names: unknown[] = [];
    for (const each of ["ArrowDown", "ArrowDown", "ArrowDown", "ArrowDown", "ArrowUp"]) {
      await key(each);
      names.push(nameOf());
    }
    expect(names).toEqual([
      "Line 1, added: one",
      "Line 1, removed: two",
      "Line 1, added: three",
      "Line 1, added: three",
      "Line 1, removed: two",
    ]);
  });

  it("comment on the line, or on those picked with Shift, by Enter", async () => {
    const { box } = await start();
    await key("ArrowDown");
    await key("ArrowDown");
    await key("ArrowDown", { shiftKey: true });
    await key("ArrowDown", { shiftKey: true });
    const chosen = picked(box);
    await key("Enter");
    expect([chosen, notes(box), focused() === area(box)]).toEqual([
      ["old(one);", "now(one);", "then(one);"],
      [["Comment on old line 2 to new line 3", "annotation-additions-3"]],
      true,
    ]);
  });

  it("pick nothing any more once the lines picked have moved", async () => {
    const { box, again } = await start();
    await key("ArrowDown");
    await key("ArrowDown", { shiftKey: true });
    again({ rows: rowsWith([["+", "// new"], ...CODE]) });
    await drawn();
    const left = picked(box);
    const line = nameOf();
    await key("Enter");
    expect([left, line, notes(box)]).toEqual([
      [],
      "Line 2, removed: old(one);",
      [["Comment on line 2", "annotation-deletions-2"]],
    ]);
  });

  it("add no line to the field while the Enter that opened it is held", async () => {
    const { box } = await start();
    await key("ArrowDown");
    await key("Enter");
    const press = (init: KeyboardEventInit) =>
      area(box)?.dispatchEvent(
        new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true, ...init }),
      );
    const goesOn = [{ repeat: true }, {}, { repeat: true }].map(press);
    expect(goesOn).toEqual([false, true, true]);
  });

  it("gather by Ctrl or Cmd with Enter, and close the field by Escape, which keeps its words", async () => {
    const { box } = await start();
    await pressNumber(box, 0);
    await write(box, "One");
    await key("Enter", { ctrlKey: true });
    await pressNumber(box, 2);
    await key("Enter", { metaKey: true });
    const blank = notes(box);
    await write(box, "Two");
    await key("Enter", { metaKey: true });
    await pressNumber(box, 3);
    await write(box, "Three");
    await key("Escape");
    await pressNumber(box, 4);
    await key("Escape");
    expect([blank.length, nameOf(), notes(box)]).toEqual([
      2,
      "Line 4: }",
      [
        ["One", "annotation-additions-1"],
        ["Two", "annotation-additions-2"],
        ["Three", "annotation-additions-3"],
      ],
    ]);
  });

  it("keep a line's focus as its file is drawn anew", async () => {
    const { box, again } = await start();
    await key("ArrowDown");
    await key("ArrowDown");
    again({ rows: rowsWith([...CODE, ["+", "more();"]]) });
    await drawn();
    expect([nameOf(), lines(box).length]).toEqual(["Line 2, removed: old(one);", 4]);
  });

  it("are the field's own while it has focus", async () => {
    const { box } = await start();
    await pressNumber(box, 2);
    await key("ArrowDown");
    const isKept = focused() === area(box);
    await key("Enter");
    expect([isKept, notes(box)]).toEqual([true, [["Comment on line 2", "annotation-additions-2"]]]);
  });
});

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
    again({ rows: rowsSaying("two"), ref });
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
    const { box } = draw(inApp().Shown, { rows: rowsOf(changesOf(repositoryOf("lark", [page]))) });
    const isColoured = await atRest(box);
    expect([isColoured, lines(box), strangers(box)]).toEqual([true, written, []]);
  });

  it("is busy until its words have their colours", async () => {
    // In a language no other test here has loaded.
    const python = repositoryOf("lark", [changedFile("retry.py", [["+", "return wait(3)"]])]);
    const { box } = draw(inApp().Shown, { rows: rowsOf(changesOf(python)) });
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

const Panel =
  (subjects: ReturnType<typeof fakeSubjects>) =>
  ({ agentId }: { agentId: string }) =>
    panelIn(
      subjects,
      createElement(ChangesPanel, {
        ...SENT_TO,
        agentId,
        data: changesOf(repositoryOf("lark", [changedFile("a.ts", CODE)])),
        failure: null,
        isReading: false,
        isFull: false,
        onReload: () => undefined,
      }),
    );

describe("in the panel", () => {
  it("keeps each agent's half-written words to itself as one is shown after the other", async () => {
    const { box, again } = draw(Panel(fakeSubjects()), { agentId: "a" });
    await drawn();
    await pressNumber(box, 2);
    await write(box, "For a");
    again({ agentId: "b" });
    await drawn();
    const none = area(box);
    await pressNumber(box, 3);
    await write(box, "For b");
    const ofB = notes(box);
    again({ agentId: "a" });
    await drawn();
    expect([none, ofB, notes(box), area(box)?.value]).toEqual([
      null,
      [["Comment on line 3", "annotation-additions-3"]],
      [["Comment on line 2", "annotation-additions-2"]],
      "For a",
    ]);
  });
});
