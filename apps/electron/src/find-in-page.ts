import { type Rectangle, nativeTheme } from "electron";
import { barKeyboard } from "./bar-keyboard.ts";
import {
  type BarAsk,
  askedByKey,
  askedByLink,
  barPage,
  barRules,
  counts,
  focuses,
  isFields,
  placeIn,
  typedAfter,
} from "./find-bar.ts";
import { finding } from "./finding.ts";
import { type OwnView, ownView } from "./own-view.ts";
import type { Pane } from "./pane.ts";

/**
 * Finds words in the document that a page shows, as a browser would: Chromium searches, and a bar
 * over the page asks for what. `apps/web/src/shell/find-in-page.ts` is the page's half.
 *
 * - Chromium's own search, as it alone reads the closed frame a web page of the notebook is in.
 * - The bar is a view of the app's own: a search moves the focus in the page it is made in, and a
 *   field there lost letters typed meanwhile. Over the page in its pane, it moves, hides and goes
 *   with it.
 * - Chromium counts the whole window. For the moment of a search the page has all but the document
 *   `inert`, which keeps it out.
 */

/** What the page hears the app by. The two are updated apart, and an older page doesn't know it. */
const EVENT = "bazhen-find";
/** Leaves the page a way to answer, once. It gets no other way to the app. */
const WAIT = `new Promise((tell) => {
  dispatchEvent(new CustomEvent("${EVENT}", { detail: { is: "wait", tell } }));
})`;
/** How long main rests before it hears the page again, which may have endless things to say. */
const HEARS_AGAIN_MS = 50;

type Asked = { is: "look" | "looked" | "left" } | { is: "done"; hadKeyboard: boolean };

export function findInPage(pane: Pane) {
  const page = pane.webContents;
  /** Made as it is first needed, and kept for the page's next search, with the words in it. */
  let bar: OwnView | null = null;
  let isOpen = false;
  let colour: string | null = null;
  /** Which page in the view main listens to. */
  let turn = 0;
  /** What was said of that page already: it may ask without end. */
  const said = new Set<string>();
  const complain = (why: string) => {
    if (said.has(why)) return;
    said.add(why);
    console.error(`bazhen: the bar that finds words in a page didn't open: ${why}`);
  };

  const ask = async (asked: Asked): Promise<unknown> =>
    page.isDestroyed()
      ? null
      : page.mainFrame.executeJavaScript(
          `dispatchEvent(new CustomEvent("${EVENT}", { detail: ${JSON.stringify(asked)} }))`,
        );
  /** As `ask`, where a page that is gone has no use for it. */
  const tell = (asked: Asked) => void ask(asked).catch(() => undefined);

  const keyboard = barKeyboard(page, () => tell({ is: "left" }));

  const search = finding({
    look: () => ask({ is: "look" }),
    looked: () => tell({ is: "looked" }),
    find: (words, step) =>
      page.findInPage(words, { findNext: step === "new", forward: step !== "previous" }),
    clear() {
      if (!page.isDestroyed()) page.stopFindInPage("clearSelection");
    },
    say: (count) => bar?.run(counts(count)),
    after(ms, run) {
      const timer = setTimeout(run, ms);
      return () => clearTimeout(timer);
    },
  });
  page.on("found-in-page", (_event, found) => search.found(found));

  /** Takes the bar away. `letsGo` where the page let go of its focus for the bar, open or not. */
  const close = (letsGo = false) => {
    const hadKeyboard = keyboard.close() || letsGo;
    if (isOpen) {
      isOpen = false;
      search.ended();
      if (bar !== null) pane.uncover(bar.view);
    } else if (!letsGo) return;
    tell({ is: "done", hadKeyboard });
  };
  const act = (asked: BarAsk) => {
    if (asked === "close") close();
    else search.step(asked);
  };
  const made = (): OwnView => {
    const own = ownView(barPage(), (what) => {
      const asked = askedByLink(what);
      if (asked === null) return;
      act(asked);
      // The press took the keyboard from the field.
      if (isOpen) own.run(focuses(false));
    });
    own.view.setBackgroundColor("#00000000");
    const { webContents } = own.view;
    webContents.on("focus", () => keyboard.cameToBar());
    webContents.on("before-input-event", (event, press) => {
      if (isFields(press)) return;
      const asked = askedByKey(press);
      if (asked === null) {
        // The page's keys go on working, and the app's, which main takes from it.
        page.emit("before-input-event", event, press);
        return;
      }
      event.preventDefault();
      keyboard.takes(press);
      if (press.type === "keyDown") act(asked);
    });
    webContents.on("render-process-gone", () => {
      close();
      bar = null;
      webContents.close();
    });
    const read = async (known: string) => {
      const words = await own.ask(typedAfter(known)).catch(() => null);
      if (typeof words !== "string" || webContents.isDestroyed()) return;
      search.typed(words);
      void read(words);
    };
    void read("");
    return own;
  };
  const dress = () => {
    const scheme = nativeTheme.shouldUseDarkColors ? "dark" : "light";
    bar?.style(barRules(colour, scheme, page.getZoomFactor()));
  };
  const put = (place: Rectangle) => {
    dress();
    bar?.view.setBounds(place);
  };
  const open = (place: Rectangle) => {
    bar ??= made();
    put(place);
    if (!isOpen) pane.cover(bar.view);
    isOpen = true;
    keyboard.open(bar.view.webContents);
    bar.run(focuses(true));
  };

  /** Does what the page told, where the person is in it or in its bar. */
  const hear = (told: unknown) => {
    if (typeof told !== "object" || told === null || !("is" in told)) return;
    const place = placeIn(told, pane.view.getBounds(), page.getZoomFactor());
    switch (told.is) {
      case "open":
        if (place !== null && keyboard.isHere()) {
          open(place);
          break;
        }
        complain(place === null ? "the page gave no place for it" : "the person isn't in the page");
        close(true);
        break;
      case "moved":
        if (isOpen && place !== null) put(place);
        break;
      case "gone":
        // Before the bar was open, the page had let go of its focus for it all the same.
        close(!isOpen);
        break;
    }
  };
  const listen = async (at: number) => {
    let told: unknown;
    try {
      told = await page.mainFrame.executeJavaScript(WAIT);
    } catch {
      // The page went, and the one after it is listened to as it comes.
      return;
    }
    if (at !== turn || page.isDestroyed()) return;
    try {
      hear(told);
    } catch (error) {
      complain(String(error));
    }
    setTimeout(() => {
      if (at === turn && !page.isDestroyed()) void listen(at);
    }, HEARS_AGAIN_MS);
  };
  page.on("dom-ready", () => {
    turn += 1;
    said.clear();
    void listen(turn);
  });
  page.on("did-navigate", () => close());
  page.on("render-process-gone", () => close());
  page.on("focus", () => keyboard.cameToPage());
  page.on("before-input-event", (event, press) => {
    if (keyboard.keeps(press)) event.preventDefault();
  });
  page.once("destroyed", () => {
    turn += 1;
    const last = bar;
    bar = null;
    search.ended();
    if (last?.view.webContents.isDestroyed() === false) last.view.webContents.close();
  });

  return {
    /** Whether the bar has the keyboard. */
    hasKeyboard: () => keyboard.isBars(),
    /** The page's ground is `now`. */
    coloured(now: string | null) {
      colour = now;
      dress();
    },
    /** Gives the keyboard to the page, or to the bar where that had it last. */
    focus: () => keyboard.focus(),
  };
}
