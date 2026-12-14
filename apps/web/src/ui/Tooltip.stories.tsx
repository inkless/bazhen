import type { StoryMeta } from "../gallery/gallery.ts";
import { Button } from "./Button.tsx";
import { Icon } from "./Icon.tsx";
import { Tooltip } from "./Tooltip.tsx";

export default { title: "Tooltip", component: Tooltip } satisfies StoryMeta;

/**
 * Held open, as it shows on hover or keyboard focus; below the trigger, so the frame's top has room.
 * It repeats the name of a button that shows only an icon: a tooltip never holds what touch, which
 * can't hover, or a screen reader would then miss.
 */
export const Open = () => (
  <Tooltip text="Close agent" placement="bottom" defaultOpen>
    <Button variant="quiet" aria-label="Close agent">
      <Icon name="x" size="sm" />
    </Button>
  </Tooltip>
);
