import type { WebContents } from "electron";

/** How often the pages hear again that the person is there: a page counts on it for a minute. */
export const AGAIN_MS = 25_000;
/** What a page of Bazhen's hears it by (apps/web, main.tsx). An older one doesn't know it. */
const EVENT = "bazhen-attended";

/**
 * Whether the person has the app before them, by what `asks` answers. `tells` hears it at each look
 * that finds them there, and once as they no longer are.
 */
export function sight(asks: () => Promise<boolean>, tells: (isThere: boolean) => void) {
  let isThere = false;
  let looks = 0;
  return {
    /** What the last look found. */
    isThere: () => isThere,
    async look() {
      const turn = (looks += 1);
      const found = await asks().catch(() => false);
      if (turn !== looks) return;
      const isNews = found !== isThere;
      isThere = found;
      if (found || isNews) tells(found);
    },
  };
}

/** Has `page`, which isn't shown, know whether the person has the app before them all the same. */
export async function attend(page: WebContents, isThere: boolean): Promise<void> {
  if (page.isDestroyed()) return;
  const script = `dispatchEvent(new CustomEvent("${EVENT}", { detail: ${isThere} }))`;
  try {
    // Of the frame, as `webContents` would hold it back while the page loads.
    await page.mainFrame.executeJavaScript(script);
  } catch {
    // A page that crashed or is going hears nothing.
  }
}
