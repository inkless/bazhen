import { useState } from "react";
import { Button } from "./Button.tsx";
import { Dialog } from "./Dialog.tsx";
import { OverlayRoot } from "./OverlayRoot.tsx";
import { Case, type StoryMeta } from "./story-kit.tsx";

export default { title: "OverlayRoot", component: OverlayRoot } satisfies StoryMeta;

/** A dialog opened inside it mounts in the page's overlay element, or the body where there is none. */
export const WithADialog = () => {
  const [open, setOpen] = useState(false);
  return (
    <Case label="opens in the overlays">
      <OverlayRoot container="overlays">
        <Button onPress={() => setOpen(true)}>Open</Button>
        <Dialog isOpen={open} onOpenChange={setOpen} title="Mounted beside the app">
          Every dialog, sheet, menu and toast mounts in one element.
        </Dialog>
      </OverlayRoot>
    </Case>
  );
};
