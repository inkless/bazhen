import { HOLDER_CELLS } from "@bazhen/protocol/web";
import type { IUnicodeVersionProvider, Terminal } from "@xterm/xterm";

const LAST_CODE_POINT = 0x10ffff;

/** How many cells each code point takes in the holder's terminal: 1.1 MB, which sessions share. */
const cells = new Uint8Array(LAST_CODE_POINT + 1).fill(1);
for (const [first = 0, last = 0] of HOLDER_CELLS.zero) cells.fill(0, first, last + 1);
for (const [first = 0, last = 0] of HOLDER_CELLS.two) cells.fill(2, first, last + 1);

/** xterm.js packs what it keeps of a character as `width << 1 | joins`. */
const widthOf = (properties: number) => (properties >> 1) & 3;

/**
 * The holder's widths, which count characters one at a time: a variation selector or a joiner
 * takes no cell and widens nothing, so xterm.js's grapheme addon would part from it.
 */
class HolderWidths implements IUnicodeVersionProvider {
  readonly version = "holder";

  wcwidth(code: number): 0 | 1 | 2 {
    const width = cells[code];
    return width === 0 || width === 2 ? width : 1;
  }

  /**
   * A character of no width joins the cell before the cursor even with no `preceding`, which
   * xterm.js forgets at each escape sequence: not joined, it would take a cell of its own. It
   * keeps the width it joins, which xterm.js subtracts.
   */
  charProperties(code: number, preceding: number): number {
    const width = this.wcwidth(code);
    return width === 0 ? (widthOf(preceding) << 1) | 1 : width << 1;
  }
}

/** Gives characters the widths the holder gives them, so its cursor and the page's agree. */
export function measureWidths(term: Pick<Terminal, "unicode">): void {
  const widths = new HolderWidths();
  term.unicode.register(widths);
  term.unicode.activeVersion = widths.version;
}
