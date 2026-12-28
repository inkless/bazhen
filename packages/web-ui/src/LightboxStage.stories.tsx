import { useState } from "react";
import { Button } from "./Button.tsx";
import { Lightbox, LightboxStage } from "./Lightbox.tsx";
import type { StoryMeta } from "./story-kit.tsx";

export default {
  title: "Lightbox stage",
  component: LightboxStage,
  overlay: true,
} satisfies StoryMeta;

/** Words, while there is no picture or it can't be shown. */
export const Words = () => {
  const [isOpen, setOpen] = useState(true);
  return (
    <>
      <Button onPress={() => setOpen(true)}>Open the picture</Button>
      {isOpen && (
        <Lightbox name="cart.png" onClose={() => setOpen(false)}>
          <LightboxStage size={null}>
            <p>Reading the picture…</p>
          </LightboxStage>
        </Lightbox>
      )}
    </>
  );
};
