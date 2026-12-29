/** A line of either text: in both, only in the old one, or only in the new one. */
export interface DiffLine {
  readonly kind: "same" | "removed" | "added";
  readonly text: string;
}

/** Unchanged lines left out between the changes. */
export interface Skipped {
  readonly kind: "skipped";
  readonly count: number;
}

/** The most pairs of lines compared; past it, all that differs shows as removed, then added. */
const PAIRS_MAX = 4_000_000;

const as = (kind: DiffLine["kind"], lines: readonly string[]) =>
  lines.map((text): DiffLine => ({ kind, text }));

/** The lines of both texts, and how many are the same at their start and at their end. */
function sides(before: string, after: string) {
  const old = before.split("\n");
  const now = after.split("\n");
  const shorter = Math.min(old.length, now.length);
  let start = 0;
  while (start < shorter && old[start] === now[start]) start++;
  let end = 0;
  while (end < shorter - start && old.at(-1 - end) === now.at(-1 - end)) end++;
  return { old, now, start, end };
}

const isPast = (old: number, now: number) => old * now > PAIRS_MAX;

/** Whether so much differs that `lineDiff` shows it as removed, then added, and compares no line. */
export function isPastComparing(before: string, after: string): boolean {
  const { old, now, start, end } = sides(before, after);
  return isPast(old.length - end - start, now.length - end - start);
}

/** Every line of both texts, in order: what the new one lacks before what it has instead. */
export function lineDiff(before: string, after: string): DiffLine[] {
  const { old, now, start, end } = sides(before, after);
  return [
    ...as("same", old.slice(0, start)),
    ...middle(old.slice(start, old.length - end), now.slice(start, now.length - end)),
    ...as("same", old.slice(old.length - end)),
  ];
}

/** The diff that keeps the most lines. */
function middle(old: readonly string[], now: readonly string[]): DiffLine[] {
  if (isPast(old.length, now.length)) return [...as("removed", old), ...as("added", now)];
  const width = now.length + 1;
  /** At `i * width + j`, how many lines `old` from `i` and `now` from `j` can keep. */
  const kept = new Uint32Array((old.length + 1) * width);
  const at = (i: number, j: number) => kept[i * width + j] ?? 0;
  for (let i = old.length - 1; i >= 0; i--) {
    for (let j = now.length - 1; j >= 0; j--) {
      kept[i * width + j] =
        old[i] === now[j] ? at(i + 1, j + 1) + 1 : Math.max(at(i + 1, j), at(i, j + 1));
    }
  }
  const lines: DiffLine[] = [];
  let j = 0;
  for (const [i, text] of old.entries()) {
    while (j < now.length && now[j] !== text && at(i, j + 1) > at(i + 1, j)) {
      lines.push({ kind: "added", text: now[j++] ?? "" });
    }
    if (now[j] === text) {
      lines.push({ kind: "same", text });
      j++;
    } else lines.push({ kind: "removed", text });
  }
  return [...lines, ...as("added", now.slice(j))];
}

/** The changes, each with up to `context` unchanged lines around it, and what is left out. */
export function changedParts(lines: readonly DiffLine[], context: number): (DiffLine | Skipped)[] {
  const near = new Set<number>();
  for (const [i, { kind }] of lines.entries()) {
    if (kind === "same") continue;
    for (let shown = i - context; shown <= i + context; shown++) near.add(shown);
  }
  const parts: (DiffLine | Skipped)[] = [];
  let count = 0;
  for (const [i, line] of lines.entries()) {
    if (!near.has(i)) {
      count++;
      continue;
    }
    if (count > 0) parts.push({ kind: "skipped", count });
    count = 0;
    parts.push(line);
  }
  if (count > 0) parts.push({ kind: "skipped", count });
  return parts;
}
