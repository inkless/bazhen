import type { ReactNode } from "react";
import { ToastQueue } from "react-stately";

/** What a toast says, and the one thing it lets the person do about it. */
export interface ToastContent {
  readonly message: ReactNode;
  /** Said after the message, which leads in bold on a failure. An empty one is none. */
  readonly detail?: string | undefined;
  readonly action?: { readonly label: string; readonly onAction: () => void } | undefined;
  /** It reports something that failed: it says so in its message too, and stays until closed. */
  readonly failure?: boolean | undefined;
}

/** What a toast may carry beside its message. */
export type ToastOptions = Omit<ToastContent, "message"> & {
  /** How long it stays, in ms, where nothing keeps it until it is closed: `TOAST_TIMEOUT` if unsaid. */
  readonly timeout?: number | undefined;
  /** Called as it closes, whoever closes it. */
  readonly onClose?: (() => void) | undefined;
};

/**
 * How long a toast with nothing to act on stays, in ms. React Aria pauses it while it's hovered or
 * focused, and `holdWhileHidden` while the page is hidden.
 */
export const TOAST_TIMEOUT = 5000;

/** A queue of toasts: the app keeps one, `toasts`, and a story makes its own. */
export const toastQueue = () => new ToastQueue<ToastContent>({ maxVisibleToasts: 3 });

/** The app's toasts, which `Toasts` shows. */
export const toasts = toastQueue();

/**
 * Shows `message` as a toast, and returns its key. One with an action, or a failure, stays until
 * it is closed, since it asks for something; the rest close after `timeout`.
 */
export function toast(
  message: ReactNode,
  { detail, action, failure, timeout = TOAST_TIMEOUT, onClose }: ToastOptions = {},
  queue: ToastQueue<ToastContent> = toasts,
): string {
  const stays = action !== undefined || failure === true;
  const content = { message, detail: detail === "" ? undefined : detail, action, failure };
  return queue.add(content, {
    ...(stays ? {} : { timeout }),
    ...(onClose === undefined ? {} : { onClose }),
  });
}

/** What holding the toasts needs of the page: whether it is hidden, and word when that changes. */
export interface Visibility {
  readonly hidden: () => boolean;
  /** Calls `changed` each time the page is hidden or shown, until the returned stop. */
  readonly onChange: (changed: () => void) => () => void;
}

/** The toasts' region, as `regionHeld` reads it. */
export interface Region {
  hasAttribute(name: string): boolean;
  matches(selectors: string): boolean;
}

/**
 * Whether React Aria holds the toasts' timers for the region: hovered as React Aria tracks it,
 * whose hover can end only after the page is shown again, not as CSS's `:hover` has it; or holding
 * focus, which React Aria tracks from the same focus events as `:focus-within`. Resuming a timer
 * that runs starts a second one, so the page must never resume what React Aria will.
 */
export const regionHeld = (region: Region): boolean =>
  region.hasAttribute("data-hovered") || region.matches(":focus-within");

/**
 * Holds the queue's timers while the page is hidden, so no toast closes unseen, and lets them go
 * when it is shown, unless `held` says the region is hovered or focused, which holds them too.
 * Returns the stop.
 */
export function holdWhileHidden(
  queue: ToastQueue<ToastContent>,
  page: Visibility,
  held: () => boolean,
): () => void {
  return page.onChange(() => {
    if (page.hidden()) queue.pauseAll();
    else if (!held()) queue.resumeAll();
  });
}

/**
 * Holds the timers of toasts that appeared while the page is hidden: a toast starts its own timer
 * as it is drawn, so this runs after, each time the toasts change.
 */
export function holdIfHidden(queue: ToastQueue<ToastContent>, page: Visibility): void {
  if (page.hidden()) queue.pauseAll();
}
