import { Button } from "./Button.tsx";
import { Popover } from "./Popover.tsx";
import type { StoryMeta } from "./story-kit.tsx";

export default { title: "Popover", component: Popover, overlay: true } satisfies StoryMeta;

export const Open = () => (
  <Popover trigger={<Button>Attach</Button>} title="Attach from a terminal" defaultOpen>
    <p>Run this where you want the agent's terminal; it shares the session with this page.</p>
    <pre>bazhen attach reviewer</pre>
  </Popover>
);
