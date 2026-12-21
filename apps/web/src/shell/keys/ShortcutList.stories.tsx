import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { useState } from "react";
import { ShortcutList, type ShortcutListProps } from "./ShortcutList.tsx";

// Named apart from the proof of concept's list, whose stories the gallery shows beside these
// until apps/poc is deleted.
export default { title: "AppShortcutList", component: ShortcutList } satisfies StoryMeta;

/** Open as the story draws, so its screenshot is the list; Escape or the close still close it. */
function Open(props: Omit<ShortcutListProps, "isOpen" | "onOpenChange">) {
  const [isOpen, setOpen] = useState(true);
  return <ShortcutList {...props} isOpen={isOpen} onOpenChange={setOpen} />;
}

/** Linux's keys, with the browsers' caveats on the keys they may take. */
export const Linux = () => <Open side="end" platformChoice apple={false} />;

/** A Mac's keys, with their caveats. */
export const Mac = () => <Open side="end" platformChoice apple />;
