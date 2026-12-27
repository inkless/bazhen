import type { IBufferRange, ILinkHandler, Terminal } from "@xterm/xterm";
import { type Place, addressesAt } from "./find-links.ts";

/** Where an address leads, and the way there. */
export interface Lead {
  /** The whole address, as it is opened. */
  readonly address: string;
  open(): void;
}

/** What the app makes of an address a program printed, which no one vouches for: null for one it doesn't open. */
export type LeadOf = (address: string) => Lead | null;

/** What a view says of a link. */
export interface LinkShown {
  readonly address: string;
  /**
   * What opens it: a click, a click with Ctrl or a Mac's Cmd, or a button beside the address, for a
   * finger, which can't be over a link before it taps one.
   */
  readonly by: "click" | "ctrl" | "cmd" | "button";
  /** Whether the screen has more room above the link than below it, so what is said of it goes there. */
  readonly isLow: boolean;
}

export interface Links {
  /** Whether a press here is on a link it may open, so that the program isn't to hear of it. */
  takes(press: MouseEvent): boolean;
  /** Opens the link that waits for its button. */
  open(): void;
  /** Says nothing of a link any more. */
  forget(): void;
  detach(): void;
}

interface LinksOptions {
  readonly leadOf: LeadOf;
  readonly hasMouse: () => boolean;
  readonly isMac: () => boolean;
  readonly shown: (now: LinkShown | null) => void;
}

/** A link the pointer is on. */
interface Over {
  readonly lead: Lead;
  readonly range: IBufferRange;
  /** The program marked its text as a link, so the text may say another address or none. */
  readonly isMarked: boolean;
}

const isWithin = ({ x, y }: Place, start: Place, end: Place) =>
  (y > start.y || (y === start.y && x >= start.x)) && (y < end.y || (y === end.y && x <= end.x));

/**
 * Opens the links in a terminal's text: those a program marked, by OSC 8, and http(s) addresses
 * printed as they are. A plain click opens one, unless the program asked for the mouse: such a click
 * is the program's, and one with Ctrl, or Cmd on a Mac, opens it. A tap opens one either way, as a
 * finger has no Ctrl. A marked link's address is said before it is opened.
 */
export function attachLinks(
  host: HTMLElement,
  term: Terminal,
  { leadOf, hasMouse, isMac, shown }: LinksOptions,
): Links {
  let over: Over | null = null;
  /** Whether the last pointer on the terminal was a finger or a pen. */
  let isTouch = false;
  let waiting: Lead | null = null;
  let isShown = false;
  /** Whether the pointer's moves are the press's own look for a link, of which nothing is said. */
  let isLooking = false;

  const say = (now: LinkShown | null) => {
    if (now === null && !isShown) return;
    isShown = now !== null;
    shown(now);
  };
  const forget = () => {
    waiting = null;
    say(null);
  };
  const isLow = ({ start, end }: IBufferRange) => {
    const top = term.buffer.active.viewportY;
    const [above, below] = [start.y - 1 - top, top + term.rows - end.y];
    return above > below;
  };

  /** Whether the click of `event` is one that opens a link, wherever it is. */
  const opens = (event: MouseEvent) => {
    if (event.button !== 0 || event.shiftKey || event.altKey) return false;
    // The Mac's other way to a right click.
    if (isMac() && event.ctrlKey) return false;
    return isTouch || !hasMouse() || (isMac() ? event.metaKey : event.ctrlKey);
  };
  /** Whether the text of a marked link is its own address, so it says where it leads. */
  const saysAddress = ({ lead, range: { start } }: Over) =>
    addressesAt(term.buffer.active, start.y - 1).some(
      (found) =>
        isWithin(start, found.start, found.end) && leadOf(found.address)?.address === lead.address,
    );

  const hover = (now: Over) => {
    over = now;
    if (isTouch || isLooking || !(now.isMarked || hasMouse())) return;
    const by = hasMouse() ? (isMac() ? "cmd" : "ctrl") : "click";
    say({ address: now.lead.address, by, isLow: isLow(now.range) });
  };
  const leave = () => {
    over = null;
    if (waiting === null) say(null);
  };
  const activate = (event: MouseEvent, now: Over) => {
    // A drag that ends where it began has selected text, and a double click a word.
    if (!opens(event) || event.detail > 1 || term.hasSelection()) return;
    if (isTouch && now.isMarked && !saysAddress(now)) {
      waiting = now.lead;
      say({ address: now.lead.address, by: "button", isLow: isLow(now.range) });
      return;
    }
    forget();
    now.lead.open();
  };

  const handler: ILinkHandler = {
    activate(event, address, range) {
      const lead = leadOf(address);
      if (lead !== null) activate(event, { lead, range, isMarked: true });
    },
    hover(_, address, range) {
      const lead = leadOf(address);
      if (lead !== null) hover({ lead, range, isMarked: true });
    },
    leave,
  };
  term.options.linkHandler = handler;
  const provider = term.registerLinkProvider({
    provideLinks(y, give) {
      const links = addressesAt(term.buffer.active, y - 1).flatMap(({ address, start, end }) => {
        const lead = leadOf(address);
        if (lead === null) return [];
        const now: Over = { lead, range: { start, end }, isMarked: false };
        return {
          text: address,
          range: now.range,
          activate: (event: MouseEvent) => activate(event, now),
          hover: () => hover(now),
          leave,
        };
      });
      give(links.length === 0 ? undefined : links);
    },
  });

  const listening = new AbortController();
  const how = { capture: true, passive: true, signal: listening.signal };
  const point = ({ pointerType }: PointerEvent) => {
    isTouch = pointerType === "touch" || pointerType === "pen";
  };
  host.addEventListener("pointermove", point, how);
  host.addEventListener(
    "pointerdown",
    (event) => {
      point(event);
      // What a tap asked is over with the next.
      if (waiting !== null) forget();
    },
    how,
  );
  // xterm.js looks for a link only as the pointer comes to another cell, and forgets the one it was
  // on once it leaves the terminal or the size changes. A press where it was before would then find
  // none, as by a second tap on a link, or by a mouse left where it was while the link's tab was open.
  // So before a press that is on none, the pointer comes there from another cell. These moves don't
  // bubble: only what looks for links hears them, and not what reports the mouse to the program.
  host.addEventListener(
    "mousedown",
    ({ clientX, clientY, buttons }) => {
      const cells = term.element?.querySelector(".xterm-screen");
      if (over !== null || !cells) return;
      const { left, right, top } = cells.getBoundingClientRect();
      const elsewhere = clientX < (left + right) / 2 ? right - 1 : left + 1;
      isLooking = true;
      for (const at of [
        { clientX: elsewhere, clientY: top + 1 },
        { clientX, clientY },
      ]) {
        cells.dispatchEvent(new MouseEvent("mousemove", { ...at, buttons }));
      }
      isLooking = false;
    },
    how,
  );
  return {
    takes: (press) => over !== null && hasMouse() && opens(press),
    open() {
      const lead = waiting;
      forget();
      lead?.open();
    },
    forget,
    detach() {
      listening.abort();
      provider.dispose();
      over = null;
      forget();
    },
  };
}
