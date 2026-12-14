import type { StoryMeta } from "../gallery/gallery.ts";
import { Button } from "./Button.tsx";
import { Tooltip } from "./Tooltip.tsx";

export default { title: "Tooltip", component: Tooltip } satisfies StoryMeta;

/** Held open, as it shows on hover or keyboard focus; below the trigger, so the frame's top has room. */
export const Open = () => (
  <Tooltip text="Close the agent and its shells" placement="bottom" defaultOpen>
    <Button variant="quiet">Close</Button>
  </Tooltip>
);
