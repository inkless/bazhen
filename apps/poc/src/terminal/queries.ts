import type { IParser } from "@xterm/xterm";

/** Which of xterm.js's parser hooks a query reaches: a CSI, a DCS or an OSC sequence. */
export type QueryHandler =
  | {
      readonly csi: {
        readonly prefix?: string;
        readonly intermediates?: string;
        readonly final: string;
      };
    }
  | { readonly dcs: { readonly intermediates: string; readonly final: string } }
  | { readonly osc: number };

/** A terminal query xterm.js 6 answers, with one query of its kind as a program writes it. */
export type AnsweredQuery = QueryHandler & { readonly asked: string };

/**
 * The terminal queries xterm.js 6 answers, which a terminal's holder answers instead. A browser
 * answering too would send its reply as input, and from a view that isn't driving it would ask for
 * the lease. The e2e key probe asks one of each (`key-probe --queries`).
 */
export const ANSWERED_QUERIES: readonly AnsweredQuery[] = [
  // DA1, DA2 and XTVERSION.
  { csi: { final: "c" }, asked: "\x1b[c" },
  { csi: { prefix: ">", final: "c" }, asked: "\x1b[>c" },
  { csi: { prefix: ">", final: "q" }, asked: "\x1b[>q" },
  // DSR, and its DEC form.
  { csi: { final: "n" }, asked: "\x1b[6n" },
  { csi: { prefix: "?", final: "n" }, asked: "\x1b[?6n" },
  // DECRQM, for an ANSI mode and a DEC one.
  { csi: { intermediates: "$", final: "p" }, asked: "\x1b[4$p" },
  { csi: { prefix: "?", intermediates: "$", final: "p" }, asked: "\x1b[?25$p" },
  // XTWINOPS, which xterm.js answers once its window options allow the report, and DECRQSS.
  { csi: { final: "t" }, asked: "\x1b[18t" },
  { dcs: { intermediates: "$", final: "q" }, asked: "\x1bP$qm\x1b\\" },
  // The colour queries: a palette entry, the foreground, the background and the cursor.
  { osc: 4, asked: "\x1b]4;1;?\x07" },
  { osc: 10, asked: "\x1b]10;?\x07" },
  { osc: 11, asked: "\x1b]11;?\x07" },
  { osc: 12, asked: "\x1b]12;?\x07" },
];

/**
 * Swallows each of `ANSWERED_QUERIES` before xterm.js answers it, as the terminal's holder does
 * (foundation-design §5.4). An OSC colour query swallowed is one that asks (`?`); one that sets a
 * colour goes on to xterm.js.
 */
export function swallowAnswered(
  parser: Pick<IParser, "registerCsiHandler" | "registerDcsHandler" | "registerOscHandler">,
): void {
  for (const query of ANSWERED_QUERIES) {
    if ("csi" in query) parser.registerCsiHandler(query.csi, swallow);
    else if ("dcs" in query) parser.registerDcsHandler(query.dcs, swallow);
    else parser.registerOscHandler(query.osc, (data) => data.includes("?"));
  }
}

const swallow = () => true;
