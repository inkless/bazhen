import {
  Text,
  UNSTABLE_Toast as AriaToast,
  UNSTABLE_ToastContent as AriaToastContent,
  UNSTABLE_ToastRegion as ToastRegion,
} from "react-aria-components";
import type { ToastQueue } from "react-stately";
import { Button } from "./Button.tsx";
import { Icon } from "./Icon.tsx";
import { type ToastContent, toasts } from "./toasts.ts";

export interface ToastsProps {
  /** The queue it shows: the app's, unless a story brings its own. */
  queue?: ToastQueue<ToastContent>;
}

/**
 * The region the queue's toasts show in, at the bottom of the page: a landmark F6 reaches. Each
 * toast has its message, its action if it has one, and a close button. A toast is read out as it
 * appears, politely as a status, or at once as an alert when it reports a failure. React Aria's
 * toast is unstable in this release, so this is the one module that takes it
 * (docs/standards/ui.md).
 */
export function Toasts({ queue = toasts }: ToastsProps) {
  return (
    <ToastRegion queue={queue} className="toasts">
      {({ toast }) => {
        const { message, action, failure = false } = toast.content;
        return (
          <AriaToast toast={toast} className={failure ? "toast toast-failure" : "toast"}>
            <AriaToastContent className="toast-content" role={failure ? "alert" : "status"}>
              {failure && <Icon name="circle-alert" size="sm" />}
              <Text slot="title" className="toast-message">
                {message}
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
            <Button slot="close" variant="quiet">
              <Icon name="x" size="sm" />
            </Button>
          </AriaToast>
        );
      }}
    </ToastRegion>
  );
}
