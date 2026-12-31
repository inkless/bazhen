import { View, WebContentsView, type WebContentsViewConstructorOptions } from "electron";

/**
 * A page in the window, with room for a view of the app's own over it: what is over the page moves,
 * hides and goes with it.
 *
 * Both are children of a plain view. Electron puts the first child of a `WebContentsView` under what
 * that shows itself, where it takes keys and nobody sees it.
 */
export function paneOf(options: WebContentsViewConstructorOptions) {
  const view = new View();
  const page = new WebContentsView(options);
  view.addChildView(page);
  view.on("bounds-changed", () => {
    const { width, height } = view.getBounds();
    page.setBounds({ x: 0, y: 0, width, height });
  });
  return {
    /** What the window places, shows and hides. */
    view,
    get webContents() {
      return page.webContents;
    },
    /** The ground of the page, seen before it has drawn. */
    paint: (colour: string) => page.setBackgroundColor(colour),
    /** Puts `own` over the page, within its bounds. */
    cover: (own: WebContentsView) => view.addChildView(own),
    uncover: (own: WebContentsView) => view.removeChildView(own),
  };
}
export type Pane = ReturnType<typeof paneOf>;
