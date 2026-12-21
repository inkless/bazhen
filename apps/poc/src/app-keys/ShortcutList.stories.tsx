import { useState } from "react";
import { ShortcutList, type ShortcutListProps } from "./ShortcutList.tsx";
import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";

export default {
  title: "ShortcutList",
  component: ShortcutList,
  overlay: true,
} satisfies StoryMeta;

/** Open as the story draws, so its screenshot is the list; Escape or the close still close it. */
function Open(props: Omit<ShortcutListProps, "isOpen" | "onOpenChange">) {
  const [isOpen, setOpen] = useState(true);
  return <ShortcutList {...props} isOpen={isOpen} onOpenChange={setOpen} />;
}

/** Linux's keys, with Chrome's and Firefox's caveats on the keys they may take. */
export const Linux = () => <Open side="end" platformChoice apple={false} />;

/** A Mac's keys, with 1Password's caveat on the new shell's. */
export const Mac = () => <Open side="end" platformChoice apple />;

export const Filtered = () => <Open side="end" platformChoice apple={false} filter="shell" />;

export const Empty = () => <Open side="end" platformChoice apple={false} filter="zzz" />;

/** On a phone: from the bottom, with no platform switch. */
export const Phone = () => <Open side="bottom" platformChoice={false} apple />;
