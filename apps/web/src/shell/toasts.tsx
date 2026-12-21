import { Toasts } from "@bazhen/web-ui/Toast.tsx";
import { type ToastContent, toast, toastQueue } from "@bazhen/web-ui/toasts.ts";
import { createContext, type ReactNode, use, useMemo, useState } from "react";

/** What a toast may carry beside its message: a detail, one action, or that it reports a failure. */
export type ToastOptions = Omit<ToastContent, "message">;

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

/** Shows and closes the app's toasts. */
export interface ToastActions {
  /**
   * Shows a toast: one with an action, or a failure, stays until it is closed; the rest close on
   * their own. Answers the toast's key.
   */
  readonly show: (message: string, options?: ToastOptions) => string;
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
