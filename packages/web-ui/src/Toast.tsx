import {
  Text,
  UNSTABLE_Toast as AriaToast,
  UNSTABLE_ToastContent as AriaToastContent,
  UNSTABLE_ToastRegion as ToastRegion,
} from "react-aria-components";
import { useEffect, useRef } from "react";
import { type ToastQueue, useToastQueue } from "react-stately";
import { Button, IconButton } from "./Button.tsx";
import { Icon } from "./Icon.tsx";
import {
  holdIfHidden,
  holdWhileHidden,
  regionHeld,
  type ToastContent,
  toasts,
  type Visibility,
} from "./toasts.ts";

const page: Visibility = {
  hidden: () => document.visibilityState === "hidden",
  onChange: (changed) => {
    document.addEventListener("visibilitychange", changed);
    return () => document.removeEventListener("visibilitychange", changed);
  },
};

export interface ToastsProps {
  /** The queue it shows: the app's, unless a story brings its own. */
  queue?: ToastQueue<ToastContent>;
}

/**
 * The region the queue's toasts show in, at the bottom of the page: a landmark F6 reaches. Each
 * toast has its message, its action if it has one, and a close button. A toast is read out as it
 * appears, politely as a status, or at once as an alert when it reports a failure. React Aria's
 * toast is unstable in this release, so this is the one module that takes it
 * (docs/standards/ui.md). A toast's timer waits while the page is hidden, so none closes unseen.
 */
export function Toasts({ queue = toasts }: ToastsProps) {
  const region = useRef<HTMLDivElement>(null);
  // Draws again each time the toasts change, for the hold below.
  useToastQueue(queue);
  useEffect(
    () => holdWhileHidden(queue, page, () => region.current !== null && regionHeld(region.current)),
    [queue],
  );
  // After the toasts' own effects, which start a new toast's timer.
  useEffect(() => {
    holdIfHidden(queue, page);
  });
  return (
    <ToastRegion ref={region} queue={queue} className="toasts">
      {({ toast }) => {
        const { message, detail, action, failure = false } = toast.content;
        return (
          <AriaToast toast={toast} className={failure ? "toast toast-failure" : "toast"}>
            <AriaToastContent className="toast-content" role={failure ? "alert" : "status"}>
              {failure && <Icon name="circle-alert" size="sm" />}
              <Text slot="title" className="toast-message">
                {failure ? <strong className="toast-failed">{message}</strong> : message}
                {detail !== undefined && detail !== "" && ` ${detail}`}
              </Text>
            </AriaToastContent>
            {action !== undefined && (
              <Button
                onPress={() => {
                  action.onAction();
                  queue.close(toast.key);
                }}
              >
                {action.label}
              </Button>
            )}
            <IconButton slot="close" icon="x" aria-label="Close" />
          </AriaToast>
        );
      }}
    </ToastRegion>
  );
}
