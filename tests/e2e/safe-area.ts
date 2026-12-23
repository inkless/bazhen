import type { Page } from "@playwright/test";

/** How far in from each edge of the screen a notch, a corner or the home indicator reaches, in px. */
export interface Insets {
  readonly top: number;
  readonly right: number;
  readonly bottom: number;
  readonly left: number;
}

/** Gives the page `insets`, as `env(safe-area-inset-*)` reads them. Chromium's own are all 0. */
export async function setInsets(page: Page, insets: Insets): Promise<void> {
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("Emulation.setSafeAreaInsetsOverride", { insets });
}

/** Fills each region that scrolls with rows as wide as it is, past its height. */
export const fillPanes = (page: Page) =>
  page.evaluate(`(() => {
    const panes = ".bz-shell-details-body, .bz-shell-fleet, .bz-scroll-pane, .sheet-body:not(:has(.bz-shell-rail))," +
      ".bz-shell-centre:not(:has(.bz-scroll-pane, [data-terminal]))";
    for (const pane of document.querySelectorAll(panes)) {
      for (let row = 0; row < 60; row += 1) {
        const button = pane.appendChild(document.createElement("button"));
        button.textContent = "Row " + row;
        button.style.cssText = "display: block; flex: none; inline-size: 100%";
      }
    }
  })()`);

/**
 * What the page draws outside the part of the screen `insets` leave clear: each control, run of
 * text and terminal grid, by its words, with every scroller at its end. Parts a scroller cuts off
 * aren't drawn, so they don't count.
 */
export const drawnOutside = (page: Page, { top, right, bottom, left }: Insets) =>
  page.evaluate<string[]>(`(() => {
    const safe = {
      top: ${top}, left: ${left},
      right: window.innerWidth - ${right}, bottom: window.innerHeight - ${bottom},
    };
    const cut = (box, element) => {
      let { top, right, bottom, left } = box;
      for (let at = element; at !== null; at = at.parentElement) {
        const style = getComputedStyle(at);
        if (style.overflowX !== "visible" || style.overflowY !== "visible") {
          const by = at.getBoundingClientRect();
          top = Math.max(top, by.top);
          left = Math.max(left, by.left);
          right = Math.min(right, by.right);
          bottom = Math.min(bottom, by.bottom);
        }
        if (style.position === "fixed") break;
      }
      return { top, right, bottom, left };
    };
    const seen = (element) =>
      element.closest(".visually-hidden, .xterm-helpers, .xterm-accessibility, script, style") === null &&
      element.checkVisibility({ opacityProperty: true, visibilityProperty: true });
    const all = [...document.body.querySelectorAll("*")].filter(seen);
    for (const element of all) element.scrollTop = element.scrollHeight;
    const out = [];
    const check = (box, element, words) => {
      const drawn = cut(box, element);
      if (drawn.right - drawn.left <= 1 || drawn.bottom - drawn.top <= 1) return;
      const past = Object.entries({
        top: safe.top - drawn.top, left: safe.left - drawn.left,
        right: drawn.right - safe.right, bottom: drawn.bottom - safe.bottom,
      }).filter(([, by]) => by > 0.5);
      if (past.length > 0) {
        out.push(words.trim().slice(0, 40) + ": " + past.map(([edge, by]) => edge + " " + Math.round(by)).join(", "));
      }
    };
    for (const element of all) {
      if (element.matches("button, a, input, [role=tab], .xterm-screen, .toast")) {
        const name = element.matches(".xterm-screen") ? "grid" : element.textContent || element.getAttribute("aria-label");
        check(element.getBoundingClientRect(), element, name || element.tagName);
      }
      if (element.closest(".xterm") !== null) continue;
      for (const node of element.childNodes) {
        if (node.nodeType !== Node.TEXT_NODE || node.data.trim() === "") continue;
        const range = document.createRange();
        range.selectNodeContents(node);
        for (const box of range.getClientRects()) check(box, element, node.data);
      }
    }
    return [...new Set(out)];
  })()`);

/**
 * How far the last row `fillPanes` put in `region` is from each edge of the window, with every
 * scroller at its end.
 */
export const gapsOf = (page: Page, region: string) =>
  page.evaluate<Insets>(`(() => {
    const region = document.querySelector(${JSON.stringify(region)});
    for (const element of region.querySelectorAll("*")) element.scrollTop = element.scrollHeight;
    region.scrollTop = region.scrollHeight;
    const row = [...region.querySelectorAll("button")].findLast((b) => b.textContent === "Row 59");
    const box = row.getBoundingClientRect();
    return {
      top: box.top,
      right: window.innerWidth - box.right,
      bottom: window.innerHeight - box.bottom,
      left: box.left,
    };
  })()`);
