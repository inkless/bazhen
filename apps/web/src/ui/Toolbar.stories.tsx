import type { StoryMeta } from "../gallery/gallery.ts";
import { Button } from "./Button.tsx";
import { ToggleButton } from "./ToggleButton.tsx";
import { Toolbar } from "./Toolbar.tsx";

export default { title: "Toolbar", component: Toolbar } satisfies StoryMeta;

export const Keys = () => (
  <Toolbar label="Keys">
    <Button>Esc</Button>
    <Button>Tab</Button>
    <ToggleButton>Ctrl</ToggleButton>
    <ToggleButton>Alt</ToggleButton>
    <Button isDisabled>Paste</Button>
  </Toolbar>
);
