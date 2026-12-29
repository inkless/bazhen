import { isDesktop } from "../host/host.ts";

/** Forward or back, by one page. */
export type Step = -1 | 1;

/**
 * The app's own pages before and after this one, where the browser tells of them. A jump inside a
 * notebook's HTML page is a step of `history` too, and one that does nothing once that page was left
 * and come back to; this list has none of those.
 */
const pages = (): Navigation | undefined =>
  "navigation" in window ? window.navigation : undefined;

/** Where a step still on its way leads, by its place among the pages. */
let heading: number | undefined;

/**
 * Goes to the page before or after, as a browser does, or one further than a step still on its way
 * leads. From the first of the app's pages a tab goes on to what it showed before; the desktop
 * window has nothing there.
 */
export function step(by: Step): void {
  const own = pages();
  const from = heading ?? own?.currentEntry?.index;
  const to = from === undefined ? undefined : own?.entries()[from + by];
  if (own !== undefined && to !== undefined) {
    heading = to.index;
    const came = () => {
      if (heading === to.index) heading = undefined;
    };
    const { committed, finished } = own.traverseTo(to.key);
    // One that another move overtakes comes to nothing, which is no fault.
    committed?.then(came, came);
    finished?.catch(() => undefined);
  } else if (own === undefined || !isDesktop(navigator.userAgent)) {
    window.history.go(by);
  }
}
