import { useState } from "react";
import { Toasts } from "./Toast.tsx";
import { type ToastContent, toastQueue } from "./toasts.ts";
import { Case, Overlaid, type StoryMeta } from "./story-kit.tsx";

export default { title: "Toast", component: Toasts } satisfies StoryMeta;

/** A queue of its own holding `content`, with no timeout, so the toast stays for the screenshot. */
function Shown({ content, label }: { content: ToastContent; label?: string }) {
  const [queue] = useState(() => {
    const q = toastQueue();
    q.add(content);
    return q;
  });
  return (
    <Case label={label ?? ""}>
      <Overlaid>
        <Toasts queue={queue} />
      </Overlaid>
    </Case>
  );
}

/** A message, read out politely. */
export const Message = () => <Shown content={{ message: "Copied the attach command" }} />;

/** One with an action: it stays until it is used or closed. */
export const WithAction = () => {
  const [undone, setUndone] = useState(0);
  return (
    <Shown
      label={`undone: ${undone}`}
      content={{
        message: "Closed reviewer",
        action: { label: "Undo", onAction: () => setUndone((n) => n + 1) },
      }}
    />
  );
};

/** A failure: its icon and its words say so, it is read out at once, and it stays until closed. */
export const Failure = () => (
  <Shown content={{ message: "Couldn't copy the attach command", failure: true }} />
);

/** A failure with what went wrong after its message, and a retry: the mockup's failed start. */
export const FailureWithRetry = () => {
  const [retried, setRetried] = useState(0);
  return (
    <Shown
      label={`retried: ${retried}`}
      content={{
        message: "Couldn't start reviewer.",
        detail: "The daemon refused the launch: no start slot is free.",
        failure: true,
        action: { label: "Retry", onAction: () => setRetried((n) => n + 1) },
      }}
    />
  );
};
