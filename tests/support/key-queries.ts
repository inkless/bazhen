/**
 * The queries `key-probe --queries` asks while a view shows it, as a TUI does: one of each kind
 * xterm.js would answer, which the web keeps it from answering. `probe-queries.test.ts` holds this
 * to the web's own list, `ANSWERED_QUERIES`, which tests/e2e can't import.
 */
export const PROBE_QUERIES: readonly string[] = [
  "\x1b[c",
  "\x1b[>c",
  "\x1b[>q",
  "\x1b[6n",
  "\x1b[?6n",
  "\x1b[4$p",
  "\x1b[?25$p",
  "\x1b[18t",
  "\x1bP$qm\x1b\\",
  "\x1b]4;1;?\x07",
  "\x1b]10;?\x07",
  "\x1b]11;?\x07",
  "\x1b]12;?\x07",
];
