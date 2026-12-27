import type { LinePlace, Quoted } from "../../../subjects/comments.ts";

/** A line of a file's diff. */
export interface DiffLine extends LinePlace {
  /** "+", "-" or a space, then what the line says. */
  readonly marked: string;
}

const HUNK = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/;

/** The lines of git's diff `text` of one file, in the order they show. */
export function diffLines(text: string): readonly DiffLine[] {
  const lines: DiffLine[] = [];
  let old = 0;
  let now = 0;
  let isIn = false;
  for (const marked of text.split("\n")) {
    const hunk = HUNK.exec(marked);
    if (hunk !== null) {
      old = Number(hunk[1]);
      now = Number(hunk[2]);
      isIn = true;
    } else if (isIn && marked.startsWith("-")) {
      lines.push({ side: "deletions", line: old, marked });
      old += 1;
    } else if (isIn && /^[+ ]/.test(marked)) {
      lines.push({ side: "additions", line: now, marked });
      now += 1;
      if (marked.startsWith(" ")) old += 1;
    }
  }
  return lines;
}

/** Where some lines of a file stand among all of its diff's, from 0. */
export interface Span {
  readonly from: number;
  readonly to: number;
}

const isAt = (place: LinePlace) => (one: LinePlace) =>
  one.side === place.side && one.line === place.line;

/** The span from `a` to `b`, whichever comes first; null where either isn't among `lines`. */
export function spanOf(lines: readonly DiffLine[], a: LinePlace, b: LinePlace): Span | null {
  const [one, other] = [lines.findIndex(isAt(a)), lines.findIndex(isAt(b))];
  if (one < 0 || other < 0) return null;
  return { from: Math.min(one, other), to: Math.max(one, other) };
}

/** How many lines on each side of a comment's are kept to know them by. */
const AROUND = 3;

const placeOf = ({ side, line }: DiffLine): LinePlace => ({ side, line });
const markedOf = (lines: readonly DiffLine[]) => lines.map(({ marked }) => marked);

type Around = Pick<Quoted, "quote" | "before" | "after">;

/** Whether two lines are the same one: an added line is unchanged once it is in the base too. */
const isSame = (one: string, other: string | undefined) =>
  other !== undefined &&
  one.slice(1) === other.slice(1) &&
  one.startsWith("-") === other.startsWith("-");

/** Every place in `marked` that says `quote`, and whether all the lines before and after it are there. */
function placesOf(marked: readonly string[], { quote, before, after }: Around) {
  const says = (lines: readonly string[], at: number) =>
    lines.every((one, step) => isSame(one, marked[at + step]));
  return marked.flatMap((_, from) =>
    says(quote, from)
      ? [
          {
            from,
            isBefore: says(before, from - before.length),
            isAfter: says(after, from + quote.length),
          },
        ]
      : [],
  );
}

const wholeOf = (places: ReturnType<typeof placesOf>) =>
  places.filter(({ isBefore, isAfter }) => isBefore && isAfter);

/** The lines of `span`, quoted so that they are found again once the file has changed. */
export function quoted(
  file: Pick<Quoted, "repository" | "path">,
  lines: readonly DiffLine[],
  { from, to }: Span,
): Quoted | null {
  const [first, last] = [lines[from], lines[to]];
  if (first === undefined || last === undefined) return null;
  const marked = markedOf(lines);
  const around = {
    quote: marked.slice(from, to + 1),
    before: marked.slice(Math.max(0, from - AROUND), from),
    after: marked.slice(to + 1, to + 1 + AROUND),
  };
  const alike = wholeOf(placesOf(marked, around));
  return {
    repository: file.repository,
    path: file.path,
    first: placeOf(first),
    last: placeOf(last),
    ...around,
    alike: { nth: alike.findIndex((place) => place.from === from), of: alike.length },
  };
}

/** Whether `lines` are enough to know a place by: braces and blank lines stand anywhere. */
const isTelling = (lines: readonly string[]) =>
  lines.length >= AROUND && lines.some((one) => /\w/.test(one));

/**
 * Where the lines of `at` are among `lines` now, or null once they are gone or can't be told from
 * others. A comment on the wrong lines is worse than one that says its own have changed, so the
 * lines kept from around them must be there too: all of them, or all on one side. Of several places
 * that say all the same, it is the one as far down as before, while there are as many.
 */
export function found(lines: readonly DiffLine[], at: Quoted): Span | null {
  const { quote, before, after, alike } = at;
  const places = placesOf(markedOf(lines), at);
  const whole = wholeOf(places);
  const spanAt = (from: number | undefined) =>
    from === undefined ? null : { from, to: from + quote.length - 1 };
  if (whole.length > 0) {
    if (whole.length !== alike.of) return null;
    const from = whole[alike.nth]?.from;
    const line = from === undefined ? undefined : lines[from];
    const isWhereItWas = line !== undefined && isAt(at.first)(line);
    return isWhereItWas || isTelling([...before, ...after]) ? spanAt(from) : null;
  }
  const beside = places.filter(
    ({ isBefore, isAfter }) => (isBefore && isTelling(before)) || (isAfter && isTelling(after)),
  );
  return beside.length === 1 && alike.of === 1 ? spanAt(beside[0]?.from) : null;
}

/**
 * "line 46", or "lines 46 to 47", by the numbers beside them. Old and new lines are numbered apart,
 * so from one to the other it says which is which.
 */
export function linesWord({ first, last }: Pick<Quoted, "first" | "last">): string {
  if (first.side !== last.side) {
    const [from, to] = [first, last].map(
      ({ side, line }) => `${side === "deletions" ? "old" : "new"} line ${line}`,
    );
    return `${from} to ${to}`;
  }
  return first.line === last.line ? `line ${first.line}` : `lines ${first.line} to ${last.line}`;
}

const KINDS: Readonly<Record<string, string>> = { "+": ", added", "-": ", removed" };

/** What a line is called to someone who can't see its number and colour. */
export const lineName = ({ line, marked }: DiffLine): string =>
  `Line ${line}${KINDS[marked.charAt(0)] ?? ""}: ${marked.slice(1).trim() || "blank"}`;
