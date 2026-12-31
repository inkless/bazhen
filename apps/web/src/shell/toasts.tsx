import { Toasts } from "@bazhen/web-ui/Toast.tsx";
import { type ToastOptions, toast, toastQueue } from "@bazhen/web-ui/toasts.ts";
import { createContext, type ReactNode, use, useMemo, useState } from "react";

export type { ToastOptions };

type Queue = ReturnType<typeof toastQueue>;

const QueueContext = createContext<Queue | null>(null);

/**
 * The app's toasts: one queue for everything under it, drawn at the foot of the page, in a region
 * F6 reaches. Each shell keeps its own, so a test or a second window shares none.
 */
export function ToastsProvider({ children }: { children: ReactNode }) {
  const [queue] = useState(toastQueue);
  return (
    <QueueContext value={queue}>
      {children}
      <Toasts queue={queue} />
    </QueueContext>
  );
}

/** What a toast says of `what` that failed for `whom`. */
export const failedFor = (what: string, whom: ReactNode): ReactNode => (
  <>
    {what} didn't go through for {whom}.
  </>
);

/** What is read in the time most toasts show, in characters. */
const READ_AT_ONCE = 100;

/** How long a longer one shows, in ms, as one that says how to force a close too. */
export const LONG_MS = 15_000;

/** The toast on a close of `whom` that stands: no failure, as `finishes` says what finishes it. */
export const stillClosing = (whom: ReactNode, finishes: string): [ReactNode, ToastOptions] => [
  <>{whom} is still closing.</>,
  { detail: finishes, timeout: finishes.length > READ_AT_ONCE ? LONG_MS : undefined },
];

/** Shows and closes the app's toasts. */
export interface ToastActions {
  /**
   * Shows a toast: one with an action, or a failure, stays until it is closed; the rest close on
   * their own. Answers the toast's key.
   */
  readonly show: (message: ReactNode, options?: ToastOptions) => string;
  /** Closes the toast `key` names, if it still shows, as when what it was about has gone. */
  readonly close: (key: string) => void;
}

/** The app's toasts, the same object each draw. Used outside the shell, it throws. */
export function useToast(): ToastActions {
  const queue = use(QueueContext);
  if (queue === null) throw new Error("useToast was used outside the shell");
  return useMemo(
    () => ({
      show: (message, options) => toast(message, options, queue),
      close: (key) => queue.close(key),
    }),
    [queue],
  );
}
