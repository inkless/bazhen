import type { StoryMeta } from "../gallery/gallery.ts";
import { Button } from "./Button.tsx";
import { Popover } from "./Popover.tsx";

export default { title: "Popover", component: Popover } satisfies StoryMeta;

export const Open = () => (
  <Popover trigger={<Button>Attach</Button>} title="Attach from a terminal" defaultOpen>
    <p>Run this where you want the agent's terminal; it shares the session with this page.</p>
    <pre>bazhen attach reviewer</pre>
  </Popover>
);
