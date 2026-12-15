import { useState } from "react";
import type { StoryMeta } from "../gallery/gallery.ts";
import { Sheet, type SheetProps } from "./Sheet.tsx";

export default { title: "Sheet", component: Sheet } satisfies StoryMeta;

/** Open as the story draws, so its screenshot is the sheet; Escape or the close still close it. */
function Open({ side, title }: Pick<SheetProps, "side" | "title">) {
  const [isOpen, setOpen] = useState(true);
  return (
    <Sheet side={side} title={title} isOpen={isOpen} onOpenChange={setOpen}>
      <p>What the {title.toLowerCase()} panel shows.</p>
    </Sheet>
  );
}

export const End = () => <Open side="end" title="Details" />;

export const Start = () => <Open side="start" title="Fleet" />;

export const Bottom = () => <Open side="bottom" title="Needs you" />;
