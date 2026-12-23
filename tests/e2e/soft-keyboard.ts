import type { Page } from "@playwright/test";
import { terminalGrid } from "./page.ts";

/**
 * A soft keyboard, as the page sees one: the visual viewport shrinks from the bottom, a frame at a
 * time, and says so, while the window keeps its size, as iOS does.
 */
export const softKeyboard = (page: Page) =>
  page.addInitScript(`{
    const real = window.visualViewport;
    const fake = new EventTarget();
    let covered = 0;
    Object.defineProperties(fake, {
      width: { get: () => innerWidth },
      height: { get: () => innerHeight - covered },
      offsetTop: { get: () => 0 },
      offsetLeft: { get: () => 0 },
      pageTop: { get: () => scrollY },
      pageLeft: { get: () => scrollX },
      scale: { get: () => 1 },
    });
    real?.addEventListener("resize", () => fake.dispatchEvent(new Event("resize")));
    Object.defineProperty(window, "visualViewport", { value: fake, configurable: true });
    globalThis.bazhenKeyboard = async (px) => {
      const from = covered;
      for (let frame = 1; frame <= 12; frame++) {
        await new Promise(requestAnimationFrame);
        covered = Math.round(from + ((px - from) * frame) / 12);
        fake.dispatchEvent(new Event("resize"));
      }
    };
  }`);

/** Each resize the page sends for its terminals, as it sends them. */
export function resizesSent(page: Page): string[] {
  const sent: string[] = [];
  page.on("websocket", (ws) => {
    ws.on("framesent", ({ payload }) => {
      if (typeof payload === "string" && payload.includes('"resize"')) sent.push(payload);
    });
  });
  return sent;
}

/**
 * How many more rows the terminal has room for than its grid has. A resize the page has yet to
 * send, as it holds one until the room stops changing, leaves this other than 0.
 */
export async function rowsToSpare(page: Page): Promise<number> {
  const rows = Number((await terminalGrid(page))?.split("x")[1]);
  return page.evaluate<number>(`(() => {
    const padding = getComputedStyle(document.querySelector(".terminal-host > .xterm"));
    const room = document.querySelector(".terminal-host").clientHeight -
      parseFloat(padding.paddingTop) - parseFloat(padding.paddingBottom);
    const row = document.querySelector(".terminal-well .xterm-screen").clientHeight / ${rows};
    return Math.floor(room / row) - ${rows};
  })()`);
}
