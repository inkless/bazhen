import type { Means } from "./closed.ts";
import { type Ask, READY } from "./drawing-says.ts";

const SVG = '<svg xmlns="http://www.w3.org/2000/svg"><g/></svg>';
/** A chart 1,000 wide as it is written, which is drawn 300 wide for a place it is far too wide for. */
export const drawing = ({ id, room }: Ask) => {
  const width = room !== null && 1_000 * 0.6 > room ? 300 : 1_000;
  const said = { is: "drawn", id, light: SVG, dark: SVG, width, height: 50, written: 1_000 };
  return { ...said, kind: "flowchart-v2", words: "Start, Done" };
};
/** What the library does with a chart it is asked for: what it answers. */
export type Does = (ask: Ask) => unknown;

/** What draws charts as `does` says; nothing that is waited for takes any time. */
export function meansOf(does: Does = drawing) {
  const seen = { asked: [] as Ask[], opened: 0, closed: 0 };
  const means: Means = {
    library: () => Promise.resolve("library"),
    open: (heard) => {
      seen.opened += 1;
      return Promise.resolve({
        say: (told) => {
          if (!("library" in told)) seen.asked.push(told);
          const said = "library" in told ? READY : does(told);
          queueMicrotask(() => heard(said));
        },
        close: () => (seen.closed += 1),
      });
    },
    now: () => 0,
    after: () => () => {},
  };
  return { means, seen };
}
