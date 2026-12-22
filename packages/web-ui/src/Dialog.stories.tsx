import { useState } from "react";
import { Button } from "./Button.tsx";
import { Dialog } from "./Dialog.tsx";
import { Menu } from "./Menu.tsx";
import { Popover } from "./Popover.tsx";
import { Toasts } from "./Toast.tsx";
import { toastQueue } from "./toasts.ts";
import type { StoryMeta } from "./story-kit.tsx";

export default { title: "Dialog", component: Dialog, overlay: true } satisfies StoryMeta;

/** Open as the story draws, so its screenshot is the dialog; Escape still closes it. */
const useOpen = () => useState(true);

export const Form = () => {
  const [isOpen, setOpen] = useOpen();
  return (
    <Dialog
      title="Start an agent"
      isOpen={isOpen}
      onOpenChange={setOpen}
      actions={
        <>
          <Button slot="close">Cancel</Button>
          <Button slot="close" variant="attention">
            Start
          </Button>
        </>
      }
    >
      <p>It starts in the project's folder, on the default harness.</p>
      <label>
        Name <input defaultValue="reviewer" />
      </label>
    </Dialog>
  );
};

export const Alert = () => {
  const [isOpen, setOpen] = useOpen();
  return (
    <Dialog
      role="alertdialog"
      title="Close this agent?"
      isOpen={isOpen}
      onOpenChange={setOpen}
      actions={
        <>
          <Button slot="close">Cancel</Button>
          <Button slot="close" variant="danger">
            Close
          </Button>
        </>
      }
    >
      <p>Its terminal ends, and what it was doing stops.</p>
    </Dialog>
  );
};

const LINES = Array.from({ length: 40 }, (_, i) => `Line ${String(i + 1)} of what it will do.`);

export const LongBody = () => {
  const [isOpen, setOpen] = useOpen();
  return (
    <Dialog
      title="What this changes"
      isOpen={isOpen}
      onOpenChange={setOpen}
      actions={<Button slot="close">Done</Button>}
    >
      {LINES.map((line) => (
        <p key={line}>{line}</p>
      ))}
    </Dialog>
  );
};

export const Trigger = () => (
  <Dialog title="Start an agent" trigger={<Button icon="plus">Agent</Button>}>
    <p>It starts in the project's folder.</p>
  </Dialog>
);

/**
 * Held open with overlays of its own, a menu and a popover with a field, and a toast beside it:
 * each stays usable while the modal is up.
 */
export const WithOverlays = () => {
  const [isOpen, setOpen] = useOpen();
  const [sorted, setSorted] = useState("as started");
  const [undone, setUndone] = useState(0);
  const [queue] = useState(() => {
    const q = toastQueue();
    q.add({
      message: "Closed reviewer",
      action: { label: "Undo", onAction: () => setUndone((n) => n + 1) },
    });
    return q;
  });
  return (
    <>
      <Toasts queue={queue} />
      <Dialog
        title="Arrange the fleet"
        isOpen={isOpen}
        onOpenChange={setOpen}
        actions={
          <Button slot="close" variant="primary">
            Done
          </Button>
        }
      >
        <p>{`Sorted ${sorted}; undone ${undone} times.`}</p>
        <Menu
          trigger={<Button>Sort</Button>}
          items={[
            { id: "by name", label: "By name" },
            { id: "by state", label: "By state" },
          ]}
          onAction={setSorted}
          apple={false}
        />{" "}
        <Popover trigger={<Button>Filter</Button>} title="Filter the fleet">
          <label>
            Name <input defaultValue="reviewer" />
          </label>
        </Popover>
      </Dialog>
    </>
  );
};
