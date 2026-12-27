import type { CodeViewHandle } from "@pierre/diffs/react";
import { type RefObject, useCallback, useEffect, useEffectEvent, useRef, useState } from "react";
import type { LinePlace } from "../../../subjects/comments.ts";
import { type DiffLine, lineName, type Span, spanOf } from "./diff-lines.ts";
import type { Noted } from "./notes.ts";

/** A line among all that show. */
export interface LineAt extends LinePlace {
  /** Its file's. */
  readonly id: string;
}

/** A file whose lines show. */
export interface ShownFile {
  readonly id: string;
  readonly lines: readonly DiffLine[];
}

/** Lines being picked, by keys or by a drag: from where they were begun to the last. */
interface Picked {
  readonly id: string;
  readonly from: LinePlace;
  readonly to: LinePlace;
  /** Its file's lines then: once they are others, what was picked is no longer where it was. */
  readonly lines: readonly DiffLine[];
}

const isSameText = (one: readonly DiffLine[], other: readonly DiffLine[]) =>
  one === other ||
  (one.length === other.length &&
    one.every(({ marked, line }, at) => marked === other[at]?.marked && line === other[at]?.line));

const STEPS: Readonly<Record<string, 1 | -1>> = { ArrowDown: 1, ArrowUp: -1 };
const LINE = "[data-line]";
const NUMBER = "[data-column-number]";

const isNumber = (one: EventTarget) => one instanceof Element && one.matches(NUMBER);

const markOf = (element: Element) =>
  ({ "change-addition": "+", "change-deletion": "-" })[
    element.getAttribute("data-line-type") ?? ""
  ] ?? " ";

function placeOf(element: Element): LinePlace {
  const side = markOf(element) === "-" ? "deletions" : "additions";
  return { side, line: Number(element.getAttribute("data-line")) };
}

/** Gives each line `file` draws its name, and lets it take focus: the library does neither. */
function nameLines(file: Element) {
  for (const element of file.shadowRoot?.querySelectorAll<HTMLElement>(LINE) ?? []) {
    element.tabIndex = -1;
    element.setAttribute("role", "group");
    const marked = markOf(element) + element.textContent.trimEnd();
    element.setAttribute("aria-label", lineName({ ...placeOf(element), marked }));
  }
}

/** The line `by` after `at` among those of `files`, on into the next file; undefined at an end. */
export function lineAfter(files: readonly ShownFile[], at: LineAt, by: 1 | -1): LineAt | undefined {
  const file = files.findIndex(({ id }) => id === at.id);
  const lines = files[file]?.lines ?? [];
  const next = lines[(spanOf(lines, at, at)?.from ?? -2) + by];
  if (next !== undefined) return { id: at.id, side: next.side, line: next.line };
  const beside = files[file + by];
  const end = beside?.lines.at(by === 1 ? 0 : -1);
  return beside === undefined || end === undefined
    ? undefined
    : { id: beside.id, side: end.side, line: end.line };
}

const isOffPage = ({ activeElement }: Document) =>
  activeElement === null || activeElement === document.body;

/**
 * The keys of the changed lines, for someone without a mouse: an arrow goes to the next line, with
 * Shift it picks on the way, and Enter comments on what is picked, or on the line. They answer only
 * on a line, or on `code`, which holds them all: from there an arrow goes to the first in sight.
 * The library draws lines anew as it likes, so the one with focus is known by its place, and is given
 * it again.
 */
export function useLineKeys({
  view,
  code,
  files,
  onEnter,
}: {
  view: RefObject<CodeViewHandle<Noted, undefined> | null>;
  code: RefObject<HTMLDivElement | null>;
  files: readonly ShownFile[];
  onEnter: (id: string, span: Span) => void;
}) {
  const [held, setPicked] = useState<Picked | null>(null);
  const linesOf = (id: string) => files.find((file) => file.id === id)?.lines ?? [];
  const picked = held !== null && isSameText(held.lines, linesOf(held.id)) ? held : null;
  const pressedNumber = useRef<LineAt>(null);
  const focused = useRef<LineAt>(null);

  const fileOf = useCallback(
    (host: Element) =>
      view.current
        ?.getInstance()
        ?.getRenderedItems()
        .find(({ element }) => element === host)?.id,
    [view],
  );
  const elementOf = useCallback(
    ({ id, side, line }: LineAt) => {
      const drawn = view.current?.getInstance()?.getRenderedItems();
      const root = drawn?.find((one) => one.id === id)?.element.shadowRoot;
      const same = [...(root?.querySelectorAll<HTMLElement>(`[data-line="${line}"]`) ?? [])];
      return same.find((element) => placeOf(element).side === side);
    },
    [view],
  );
  /** The line `event` came from. */
  const lineOf = useCallback(
    (event: Event): LineAt | null => {
      const line = event.composedPath().find((one) => one instanceof Element && one.matches(LINE));
      if (!(line instanceof Element)) return null;
      const root = line.getRootNode();
      const id = root instanceof ShadowRoot ? fileOf(root.host) : undefined;
      return id === undefined ? null : { id, ...placeOf(line) };
    },
    [fileOf],
  );

  /** The line whose number `event` came from. */
  const numberOf = useCallback(
    (event: Event): LineAt | null => {
      const number = event.composedPath().find(isNumber);
      if (!(number instanceof Element)) return null;
      const root = number.getRootNode();
      const id = root instanceof ShadowRoot ? fileOf(root.host) : undefined;
      const line = Number(number.getAttribute("data-column-number"));
      const side = markOf(number) === "-" ? "deletions" : "additions";
      return id === undefined ? null : { id, side, line };
    },
    [fileOf],
  );

  /** Puts focus on the line at `at`, and brings it into sight; on all of them where it is gone. */
  const focusLine = useCallback(
    (at: LineAt) => {
      focused.current = at;
      const { id, side, line } = at;
      view.current?.scrollTo({
        type: "line",
        id,
        side,
        lineNumber: line,
        align: "nearest",
        behavior: "instant",
      });
      const drawn = elementOf(at);
      if (drawn !== undefined) {
        drawn.focus({ preventScroll: true });
        return;
      }
      requestAnimationFrame(() =>
        requestAnimationFrame(() => {
          if (focused.current === at) {
            (elementOf(at) ?? code.current)?.focus({ preventScroll: true });
          }
        }),
      );
    },
    [view, code, elementOf],
  );

  /** For the library to call as it has drawn a file. */
  const onDrawn = useCallback(
    (file: HTMLElement, _: unknown, phase: string) => {
      if (phase === "unmount") return;
      nameLines(file);
      const at = focused.current;
      if (at !== null && fileOf(file) === at.id && isOffPage(document)) {
        elementOf(at)?.focus({ preventScroll: true });
      }
    },
    [fileOf, elementOf],
  );

  /** The first line that no head or edge covers. */
  const firstInSight = (): LineAt | undefined => {
    const top = code.current?.getBoundingClientRect().top ?? 0;
    for (const { id, element } of view.current?.getInstance()?.getRenderedItems() ?? []) {
      const head = element.querySelector(".changes-file")?.getBoundingClientRect().bottom ?? top;
      const lines = [...(element.shadowRoot?.querySelectorAll(LINE) ?? [])];
      const line = lines.find((one) => one.getBoundingClientRect().top >= Math.max(top, head) - 1);
      if (line !== undefined) return { id, ...placeOf(line) };
    }
    const [file] = files;
    const [line] = file?.lines ?? [];
    return file === undefined || line === undefined
      ? undefined
      : { id: file.id, side: line.side, line: line.line };
  };

  const step = (at: LineAt | null, by: 1 | -1, isPicking: boolean) => {
    const next = at === null ? firstInSight() : lineAfter(files, at, by);
    if (next === undefined || (isPicking && at !== null && next.id !== at.id)) return;
    const from = at !== null && picked?.id === at.id ? picked.from : at;
    setPicked(
      isPicking && from !== null ? { id: next.id, from, to: next, lines: linesOf(next.id) } : null,
    );
    focusLine(next);
  };

  const press = useEffectEvent((event: KeyboardEvent) => {
    if (event.defaultPrevented || event.isComposing) return;
    if (event.ctrlKey || event.altKey || event.metaKey) return;
    const at = lineOf(event);
    if (at === null && event.composedPath()[0] !== code.current) return;
    const by = STEPS[event.key];
    if (by !== undefined) {
      event.preventDefault();
      step(at, by, event.shiftKey);
    } else if (event.key === "Enter" && at !== null && !event.shiftKey) {
      event.preventDefault();
      const lines = linesOf(at.id);
      const { from, to } = picked?.id === at.id ? picked : { from: at, to: at };
      const span = spanOf(lines, from, to);
      setPicked(null);
      if (span !== null) onEnter(at.id, span);
    }
  });

  useEffect(() => {
    const all = code.current;
    const keep = (event: Event) => {
      focused.current = lineOf(event);
    };
    const onKey = (event: KeyboardEvent) => press(event);
    // A touch's mouse events come after it, and would take focus from the field it has just opened.
    // They go to what is under the finger by then: another line, if a field above has closed.
    const holdFocus = (event: MouseEvent) => {
      if (pressedNumber.current !== null) event.preventDefault();
    };
    const drop = () => setPicked(null);
    const onPress = (event: Event) => {
      keep(event);
      pressedNumber.current = numberOf(event);
    };
    all?.addEventListener("keydown", onKey);
    // Focus that goes from line to line in one file isn't told outside it; a press always is.
    document.addEventListener("focusin", keep);
    document.addEventListener("pointercancel", drop);
    document.addEventListener("pointerdown", onPress);
    document.addEventListener("mousedown", holdFocus);
    return () => {
      all?.removeEventListener("keydown", onKey);
      document.removeEventListener("focusin", keep);
      document.removeEventListener("pointercancel", drop);
      document.removeEventListener("pointerdown", onPress);
      document.removeEventListener("mousedown", holdFocus);
    };
  }, [code, lineOf, numberOf]);

  return { picked, setPicked, pressedNumber, onDrawn, focusLine };
}
