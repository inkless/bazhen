/**
 * What passes between the app and Bazhen's page of the computer it runs on, the one page that gets it
 * (`preload.cts`). The page has the same in `apps/web/src/host/desktop-bridge.ts`: the two are built
 * and updated apart, so what is there already keeps its meaning, and `version` grows with what is new.
 */

/** Another computer the person added to the app. */
export interface DesktopComputer {
  /** What the app knows it by. */
  readonly id: string;
  /** What the app calls it. */
  readonly name: string;
  /** What the person types after ssh to get there. */
  readonly destination: string;
  /** It can't be reached now. */
  readonly isAway: boolean;
}

/** The computers the app shows, in the order of its strip. */
export interface DesktopComputers {
  /** The one it runs on, always the first; `isNamed` where the person gave it a name. */
  readonly home: { readonly name: string; readonly isNamed: boolean };
  readonly others: readonly DesktopComputer[];
}

/** What the person asked the app for that the page has in its Settings. */
export type DesktopOpening =
  /** The list of computers itself. */
  | { readonly what: "computers" }
  | { readonly what: "add" }
  | { readonly what: "edit"; readonly id: string };

/** What came of a change the page asked for. */
export type DesktopAnswer =
  | { readonly kind: "done" }
  /** Nothing was changed; `why` is text to show, in part from ssh or another computer. */
  | { readonly kind: "refused"; readonly why: string }
  /** The computer has no name of its own, so the person is asked for one; `name` is offered. */
  | { readonly kind: "unnamed"; readonly name: string }
  /** The person went on to something else meanwhile. */
  | { readonly kind: "given_up" };

/** What the app calls in the page. */
export interface DesktopHears {
  readonly computers: (now: DesktopComputers) => void;
  readonly open: (what: DesktopOpening) => void;
}

/** `window.bazhenDesktop`. The app decides on all of it: the page only asks. */
export interface DesktopBridge {
  /** Grows with what the page may ask: an app of 1 has no `appVersion`. */
  readonly version: number;
  /** The app's own version, as 0.1.0. */
  readonly appVersion: () => Promise<string>;
  /** Has the app tell `hears`, the computers at once. Call it once. */
  readonly listen: (hears: DesktopHears) => void;
  /** Adds the computer at `destination`, called `name` where it has none of its own. */
  readonly add: (destination: string, name: string | null) => Promise<DesktopAnswer>;
  /** Changes what the app calls the computer `id`, and how it gets there. */
  readonly edit: (id: string, name: string, destination: string) => Promise<DesktopAnswer>;
  /** Gives up an add or an edit that has no answer yet. */
  readonly giveUp: () => Promise<void>;
  /** Puts the computer `id` at the place `to` among the others, the first being 0. */
  readonly move: (id: string, to: number) => Promise<void>;
  /** Forgets the computer `id`. The page asks the person first. */
  readonly remove: (id: string) => Promise<void>;
}
