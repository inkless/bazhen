import type { AppKeyHandlers } from "./listen.ts";
import type { AppAction } from "./table.ts";

/**
 * What the desktop app tells the page shown of what the person picked in its menu, as
 * `apps/electron/src/menu-asks.ts` has it: the action, by its name here. A page that does it takes
 * the event, so the app knows an older one, which doesn't.
 */
export const MENU_EVENT = "bazhen-menu";
const IN_MENU: ReadonlySet<unknown> = new Set<AppAction>([
  "settings",
  "page.reload",
  "config.reload",
]);

/** Does what the menu asks as the action's key does it, until the returned stop. */
export function answerMenu(page: EventTarget, handlers: AppKeyHandlers): () => void {
  const answer = (event: Event) => {
    if (!(event instanceof CustomEvent)) return;
    const asked: unknown = event.detail;
    if (typeof asked !== "string" || !IN_MENU.has(asked)) return;
    const run = handlers.handler(asked);
    if (run === undefined) return;
    event.preventDefault();
    // After the app has its answer, which a reload would take away.
    setTimeout(run);
  };
  page.addEventListener(MENU_EVENT, answer);
  return () => page.removeEventListener(MENU_EVENT, answer);
}
