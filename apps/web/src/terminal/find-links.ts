/** What is used here of a buffer of xterm.js, which its headless one has too. */
interface CellBuffer {
  getLine(y: number): CellRow | undefined;
}

interface CellRow {
  readonly length: number;
  /** It goes on from the row before. */
  readonly isWrapped: boolean;
  getCell(x: number): { getChars(): string; getWidth(): number } | undefined;
}

/** A cell by its column and its row in the buffer, both from 1, as xterm.js names a link's. */
export interface Place {
  readonly x: number;
  readonly y: number;
}

/** An address in a terminal's text, from its first cell to its last. */
export interface Found {
  readonly address: string;
  readonly start: Place;
  readonly end: Place;
}

/** The most characters read either way of a row for an address that began or goes on there. */
const MOST_READ = 2048;
/**
 * How many columns a program may leave free at the edge as it breaks a word there: Claude Code
 * leaves none, and others a border's room.
 */
const EDGE = 4;

/** What an address may be made of. Any other character ends it, as a space or a quote does. */
const ADDRESS = /https?:\/\/[\w\-.~:/?#[\]@!$&'()*+,;=%\p{L}\p{M}\p{N}]+/giu;
/** What ends a sentence or an emphasis after an address, and not the address. */
const AFTER = /[.,:;!?'*([]$/;
const CLOSES: Readonly<Record<string, string>> = { ")": "(", "]": "[" };

/** A code unit of a row's text, with the cell it is in. */
interface Unit {
  readonly text: string;
  readonly at: Place;
  /** The last column of its cell, of a wide one the second. */
  readonly to: number;
}

const isBlank = ({ text }: Unit) => text.trim() === "";
const isWord = (units: readonly Unit[]) => !units.some(isBlank);
const textOf = (units: readonly Unit[]) => units.map(({ text }) => text).join("");

/** The text of the row at `y`, from 0, an empty cell being a space. */
function unitsOf(row: CellRow, y: number): Unit[] {
  const units: Unit[] = [];
  for (let x = 0; x < row.length; x++) {
    const cell = row.getCell(x);
    const width = cell?.getWidth() ?? 0;
    // The second half of a wide character.
    if (width === 0) continue;
    for (const text of (cell?.getChars() || " ").split("")) {
      units.push({ text, at: { x: x + 1, y: y + 1 }, to: x + width });
    }
  }
  return units;
}

const trimmed = (units: readonly Unit[]) =>
  units.slice(0, units.findLastIndex((u) => !isBlank(u)) + 1);

/**
 * How many cells the row at `y` is indented by where its first word goes on from the row before, or
 * null where it doesn't. The terminal says so of a row it wrapped itself. A program that breaks
 * lines itself breaks a word only if that is longer than a whole row of its text, so where one
 * reaches the edge and would be, with what the next row starts with, it is one word.
 */
function goesOn(buffer: CellBuffer, y: number): number | null {
  const [above, row] = [buffer.getLine(y - 1), buffer.getLine(y)];
  if (above === undefined || row === undefined) return null;
  if (row.isWrapped) return 0;
  const before = trimmed(unitsOf(above, y - 1));
  const after = trimmed(unitsOf(row, y));
  const edge = before.at(-1)?.to ?? 0;
  const indent = after.findIndex((unit) => !isBlank(unit));
  if (indent < 0 || edge < above.length - EDGE) return null;
  const head = before.slice(before.findLastIndex(isBlank) + 1);
  const rest = after.slice(indent);
  const blank = rest.findIndex(isBlank);
  const tail = blank < 0 ? rest : rest.slice(0, blank);
  if (head.length + tail.length <= edge - indent) return null;
  return /^https?:\/\//i.test(textOf(tail)) ? null : indent;
}

/** What the row at `y` adds to the text it is part of, by where it and the next one go on. */
function partOf(buffer: CellBuffer, y: number): Unit[] {
  const row = buffer.getLine(y);
  if (row === undefined) return [];
  const units = unitsOf(row, y).slice(goesOn(buffer, y) ?? 0);
  const next = buffer.getLine(y + 1);
  if (next?.isWrapped !== true) return trimmed(units);
  // The cell a wide character didn't fit in, before it wrapped.
  const isLeft =
    next.getCell(0)?.getWidth() === 2 && row.getCell(row.length - 1)?.getChars() === "";
  return isLeft ? units.slice(0, -1) : units;
}

/** The text of the row at `y`, with that of the rows around it which its words come from or go on in. */
function textAround(buffer: CellBuffer, y: number): Unit[] {
  const parts = [partOf(buffer, y)];
  for (let at = y, read = 0; read < MOST_READ && goesOn(buffer, at) !== null; at--) {
    if (at !== y && !isWord(parts[0] ?? [])) break;
    const part = partOf(buffer, at - 1);
    parts.unshift(part);
    read += part.length;
  }
  for (let at = y, read = 0; read < MOST_READ && goesOn(buffer, at + 1) !== null; at++) {
    if (at !== y && !isWord(parts.at(-1) ?? [])) break;
    const part = partOf(buffer, at + 1);
    parts.push(part);
    read += part.length;
  }
  return parts.flat();
}

/** `text`, which starts with an address, up to where that ends. */
function addressIn(text: string): string {
  const open: string[] = [];
  let end = 0;
  for (; end < text.length; end++) {
    const char = text.charAt(end);
    const opener = CLOSES[char];
    if (char === "(" || char === "[") open.push(char);
    // One that closes what was opened before the address, as in Markdown's `[words](address)`.
    else if (opener !== undefined && open.pop() !== opener) break;
  }
  const another = text.slice(0, end).search(/[,;'](?=https?:\/\/)/i);
  let address = text.slice(0, another < 0 ? end : another);
  while (AFTER.test(address)) address = address.slice(0, -1);
  return address;
}

/**
 * The http(s) addresses printed as plain text that the row at `y` has a part of, from 0, those whole
 * that go over several rows. What a sentence puts around one, as a full stop or brackets, isn't of it.
 */
export function addressesAt(buffer: CellBuffer, y: number): Found[] {
  const units = textAround(buffer, y);
  const text = textOf(units);
  const found: Found[] = [];
  ADDRESS.lastIndex = 0;
  for (let match = ADDRESS.exec(text); match !== null; match = ADDRESS.exec(text)) {
    const address = addressIn(match[0]);
    ADDRESS.lastIndex = match.index + address.length;
    const [first, last] = [units[match.index], units[match.index + address.length - 1]];
    if (first === undefined || last === undefined) continue;
    if (first.at.y > y + 1 || last.at.y < y + 1) continue;
    found.push({ address, start: first.at, end: { x: last.to, y: last.at.y } });
  }
  return found;
}
