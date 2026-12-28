import { WebContentsView } from "electron";
import type { Box } from "./dragging.ts";
import { askedBy } from "./own-page.ts";

/**
 * A view of the app's own, on `page`, one that `ownPage` made. It keeps nothing and loads nothing,
 * and what a link or the form in it asks for is `hears`'s.
 */
export function ownView(page: string, hears: (what: string, fields: URLSearchParams) => void) {
  const view = new WebContentsView({
    webPreferences: {
      sandbox: true,
      contextIsolation: true,
      nodeIntegration: false,
      webviewTag: false,
      focusOnNavigation: false,
      spellcheck: false,
      partition: "own",
    },
  });
  const { webContents } = view;
  webContents.setWindowOpenHandler(() => ({ action: "deny" }));
  webContents.on("will-frame-navigate", (event) => {
    event.preventDefault();
    const asked = askedBy(event.url);
    if (asked !== null) hears(asked.what, asked.fields);
  });
  let held = "";
  let rules = "";
  const run = (script: string) => {
    webContents.executeJavaScript(script).catch((error: unknown) => {
      if (!webContents.isDestroyed()) console.error(`bazhen: a page of its own: ${String(error)}`);
    });
  };
  // The page has no script of its own. Main puts what it holds in it, which is markup of main's own
  // with every text in it escaped, and leaves the focus where it was.
  const put = () =>
    run(`{
      const at = document.activeElement?.id;
      document.body.innerHTML = ${JSON.stringify(held)};
      if (at) document.getElementById(at)?.focus();
    }`);
  const dress = () =>
    run(`{
      const rules = document.getElementById("rules") ?? document.createElement("style");
      rules.id = "rules";
      rules.textContent = ${JSON.stringify(rules)};
      document.head.append(rules);
    }`);
  let isLoaded = false;
  /** What is to have the focus once the page is there. */
  let wanted: string | null = null;
  const focus = (id: string) => run(`document.getElementById(${JSON.stringify(id)})?.focus()`);
  webContents.on("did-finish-load", () => {
    isLoaded = true;
    dress();
    put();
    if (wanted !== null) focus(wanted);
  });
  webContents.loadURL(page).catch(() => undefined);
  return {
    view,
    put(body: string) {
      if (body === held) return;
      held = body;
      if (isLoaded) put();
    },
    style(next: string) {
      if (next === rules) return;
      rules = next;
      if (isLoaded) dress();
    },
    focus(id: string) {
      if (isLoaded) focus(id);
      else wanted = id;
    },
    /** Has nothing in it focused, so that no key does anything there. */
    blur: () => run("document.activeElement?.blur()"),
    /** Whether it is before the person, as Chromium tells every page. */
    isInSight: async (): Promise<boolean> =>
      webContents.executeJavaScript('document.visibilityState === "visible"'),
    /** Where each link in it that has an id is. */
    boxes: async (): Promise<readonly Box[]> =>
      webContents.executeJavaScript(`[...document.querySelectorAll("a[id]")].map((link) => {
        const { top, bottom } = link.getBoundingClientRect();
        return { id: link.id, top, bottom };
      })`),
  };
}
export type OwnView = ReturnType<typeof ownView>;
