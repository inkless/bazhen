import { describe, expect, it } from "vitest";
import headless from "@xterm/headless";
import { ANSWERED_QUERIES, swallowAnswered } from "./queries.ts";

type Query = (typeof ANSWERED_QUERIES)[number];

/**
 * Whether a handler of `query`'s kind registered before the view's swallow, as xterm.js's own
 * answering handler is, still sees `query.asked` once it is written.
 */
async function reachesXterm(query: Query, swallowed: boolean): Promise<boolean> {
  // XTWINOPS reaches no handler while the window options forbid its report.
  const term = new headless.Terminal({
    cols: 80,
    rows: 24,
    allowProposedApi: true,
    windowOptions: { getWinSizeChars: true },
  });
  let seen = false;
  const see = () => {
    seen = true;
    return false;
  };
  if ("csi" in query) term.parser.registerCsiHandler(query.csi, see);
  else if ("dcs" in query) term.parser.registerDcsHandler(query.dcs, see);
  else term.parser.registerOscHandler(query.osc, see);
  if (swallowed) swallowAnswered(term.parser);
  await new Promise<void>((resolve) => term.write(query.asked, resolve));
  term.dispose();
  return seen;
}

describe("the terminal queries xterm.js answers", () => {
  it.each(ANSWERED_QUERIES.map((q) => [JSON.stringify(q.asked), q] as const))(
    "keeps %s from xterm.js's own handler, which sees it otherwise",
    async (_, query) => {
      expect(await reachesXterm(query, false)).toBe(true);
      expect(await reachesXterm(query, true)).toBe(false);
    },
  );

  it("lets a colour that is set, not asked for, reach xterm.js", async () => {
    const term = new headless.Terminal({ cols: 80, rows: 24, allowProposedApi: true });
    const seen: string[] = [];
    // Registered first, so it runs after the view's swallow, as xterm.js's own handler would.
    term.parser.registerOscHandler(10, (data) => {
      seen.push(data);
      return false;
    });
    swallowAnswered(term.parser);
    await new Promise<void>((resolve) => term.write("\x1b]10;#123456\x07", resolve));
    term.dispose();
    expect(seen).toEqual(["#123456"]);
  });

  it("asks one query of each kind it lists, and no kind twice", () => {
    const kinds = ANSWERED_QUERIES.map((query) =>
      JSON.stringify(Object.entries(query).filter(([key]) => key !== "asked")),
    );
    expect(new Set(kinds).size).toBe(kinds.length);
  });
});
