import { type Rectangle, type WebContentsView, nativeTheme } from "electron";
import {
  type BarAsk,
  askedByKey,
  askedByLink,
  barPage,
  barRules,
  counts,
  focuses,
  placeIn,
  typedAfter,
} from "./find-bar.ts";
import { finding } from "./finding.ts";
import { type OwnView, ownView } from "./own-view.ts";

/**
 * Finds words in the document that a page shows, as a browser would: Chromium searches, and a bar
 * over the page asks for what. `apps/web/src/shell/find-in-page.ts` is the page's half.
 *
 * - Chromium's own search, as it alone reads the closed frame a web page of the notebook is in.
 * - The bar is a view of the app's own: a search moves the focus in the page it is made in, and a
 *   field there lost letters typed meanwhile. As a child of the page's view it moves, hides and goes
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
const REST_MS = 50;

type Asked = { is: "look" | "looked" } | { is: "done"; hadKeyboard: boolean };

export function findInPage(view: WebContentsView) {
  const page = view.webContents;
  /** Made as it is first needed, and kept for the page's next search, with the words in it. */
  let bar: OwnView | null = null;
  let isOpen = false;
  /** Whether the bar had the keyboard last, and not the page. */
  let isInBar = false;
  let colour: string | null = null;
  /** Which page in the view main listens to. */
  let turn = 0;

  const ask = async (asked: Asked): Promise<unknown> =>
    page.isDestroyed()
      ? null
      : page.mainFrame.executeJavaScript(
          `dispatchEvent(new CustomEvent("${EVENT}", { detail: ${JSON.stringify(asked)} }))`,
        );
  /** As `ask`, where a page that is gone has no use for it. */
  const tell = (asked: Asked) => void ask(asked).catch(() => undefined);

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

  const close = () => {
    if (!isOpen || bar === null) return;
    isOpen = false;
    search.ended();
    const hadKeyboard = isInBar;
    isInBar = false;
    // Where the person is in another program, the window gives it to the page once they are back.
    const hasKeyboard = !bar.view.webContents.isDestroyed() && bar.view.webContents.isFocused();
    view.removeChildView(bar.view);
    if (hasKeyboard) page.focus();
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
    webContents.on("focus", () => {
      isInBar = true;
    });
    webContents.on("before-input-event", (event, press) => {
      const asked = askedByKey(press);
      if (asked === null) {
        // The page's keys go on working, and the app's, which main takes from it.
        page.emit("before-input-event", event, press);
        return;
      }
      event.preventDefault();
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
    if (!isOpen) view.addChildView(bar.view);
    isOpen = true;
    isInBar = true;
    bar.view.webContents.focus();
    bar.run(focuses(true));
  };

  /** Does what the page told. Another computer's may tell anything. */
  const hear = (told: unknown) => {
    if (typeof told !== "object" || told === null || !("is" in told)) return;
    if (told.is === "gone") {
      if (isOpen) close();
      // It had asked for the bar too, and let go of its focus for it, before main listened.
      else tell({ is: "done", hadKeyboard: true });
    }
    const place = placeIn(told, view.getBounds(), page.getZoomFactor());
    if (told.is === "moved" && isOpen && place !== null) put(place);
    if (told.is !== "open") return;
    // A page that the person isn't in takes the keyboard from nothing.
    if (place !== null && (isOpen || page.isFocused())) open(place);
    else tell({ is: "done", hadKeyboard: true });
  };
  const listen = async (at: number) => {
    try {
      const told: unknown = await page.mainFrame.executeJavaScript(WAIT);
      if (at !== turn || page.isDestroyed()) return;
      hear(told);
      setTimeout(() => {
        if (at === turn && !page.isDestroyed()) void listen(at);
      }, REST_MS);
    } catch {
      // The page went, and the one after it is listened to as it comes.
    }
  };
  page.on("dom-ready", () => {
    turn += 1;
    void listen(turn);
  });
  page.on("did-navigate", close);
  page.on("render-process-gone", close);
  page.on("focus", () => {
    isInBar = false;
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
    hasKeyboard: () => isOpen && isInBar,
    /** The page's ground is `now`. */
    coloured(now: string | null) {
      colour = now;
      dress();
    },
    /** Gives the keyboard to the page, or to the bar where that had it last. */
    focus() {
      if (isOpen && isInBar && bar !== null) bar.view.webContents.focus();
      else page.focus();
    },
  };
}
