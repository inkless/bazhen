import { useState } from "react";
import { Button } from "./Button.tsx";
import { Lightbox, LightboxStage } from "./Lightbox.tsx";
import type { StoryMeta } from "./story-kit.tsx";

export default { title: "Lightbox", component: Lightbox, overlay: true } satisfies StoryMeta;

const SIZE = { width: 1800, height: 1200 };

/** A page as a picture of it would show it. */
const Drawing = () => (
  <span style={{ border: "48px solid var(--color-link)", boxSizing: "border-box" }} />
);

/** Larger than the window, so it is fitted to it; a press shows it at its own size. */
export const Whole = () => {
  const [isOpen, setOpen] = useState(true);
  return (
    <>
      <Button onPress={() => setOpen(true)}>Open the picture</Button>
      {isOpen && (
        <Lightbox name="cart.svg" onClose={() => setOpen(false)}>
          <LightboxStage size={SIZE}>
            <Drawing />
          </LightboxStage>
        </Lightbox>
      )}
    </>
  );
};
