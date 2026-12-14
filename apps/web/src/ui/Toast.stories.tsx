import { useState } from "react";
import { Case } from "../gallery/kit.tsx";
import type { StoryMeta } from "../gallery/gallery.ts";
import { Toasts } from "./Toast.tsx";
import { type ToastContent, toastQueue } from "./toasts.ts";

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
      <Toasts queue={queue} />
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
