import { ToastQueue } from "react-stately";

/** What a toast says, and the one thing it lets the person do about it. */
export interface ToastContent {
  readonly message: string;
  readonly action?: { readonly label: string; readonly onAction: () => void } | undefined;
  /** It reports something that failed: it says so in its message too, and stays until closed. */
  readonly failure?: boolean | undefined;
}

/** How long a toast with nothing to act on stays, in ms. React Aria pauses it while it's hovered or focused. */
export const TOAST_TIMEOUT = 5000;

/** A queue of toasts: the app keeps one, `toasts`, and a story makes its own. */
export const toastQueue = () => new ToastQueue<ToastContent>({ maxVisibleToasts: 3 });

/** The app's toasts, which `Toasts` shows. */
export const toasts = toastQueue();

/**
 * Shows `message` as a toast, and returns its key. One with an action, or a failure, stays until
 * it is closed, since it asks for something; the rest close after `TOAST_TIMEOUT`.
 */
export function toast(
  message: string,
  { action, failure }: Omit<ToastContent, "message"> = {},
  queue: ToastQueue<ToastContent> = toasts,
): string {
  const stays = action !== undefined || failure === true;
  return queue.add({ message, action, failure }, stays ? {} : { timeout: TOAST_TIMEOUT });
}
