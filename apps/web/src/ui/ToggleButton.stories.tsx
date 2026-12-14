import { useState } from "react";
import { Case } from "../gallery/kit.tsx";
import type { StoryMeta } from "../gallery/gallery.ts";
import { ToggleButton } from "./ToggleButton.tsx";

export default { title: "ToggleButton", component: ToggleButton } satisfies StoryMeta;

export const States = () => (
  <>
    <Case label="off">
      <ToggleButton>Ctrl</ToggleButton>
    </Case>
    <Case label="on">
      <ToggleButton defaultSelected>Ctrl</ToggleButton>
    </Case>
    <Case label="disabled">
      <ToggleButton isDisabled>Ctrl</ToggleButton>
    </Case>
    <Case label="on, disabled">
      <ToggleButton defaultSelected isDisabled>
        Ctrl
      </ToggleButton>
    </Case>
  </>
);

export const Pressed = () => {
  const [on, setOn] = useState(false);
  return (
    <Case label={on ? "held" : "released"}>
      <ToggleButton isSelected={on} onChange={setOn}>
        Alt
      </ToggleButton>
    </Case>
  );
};
