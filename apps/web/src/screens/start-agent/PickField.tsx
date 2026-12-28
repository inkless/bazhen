import { Button } from "@bazhen/web-ui/Button.tsx";
import { Icon } from "@bazhen/web-ui/Icon.tsx";
import { type KeyboardEvent, type ReactNode, useId, useRef, useState } from "react";
import { flushSync } from "react-dom";

/** A field's list: whether it is open, as `opens` has it at first, and what opens and closes it. */
export function usePick(opens = false) {
  const button = useRef<HTMLButtonElement>(null);
  const [isOpen, setOpen] = useState(opens);
  const toggle = () => setOpen(!isOpen);
  /** Closes the list, and gives the button focus back. */
  const close = () => {
    flushSync(() => setOpen(false));
    button.current?.focus();
  };
  return { button, isOpen, toggle, close };
}

export interface PickFieldProps {
  readonly label: string;
  /** What is chosen, as the button says it. */
  readonly chosen: ReactNode;
  /** The id of what is said under the field. */
  readonly describedBy?: string;
  readonly isDisabled: boolean;
  readonly pick: ReturnType<typeof usePick>;
  /** The list, drawn only while it is open. */
  readonly children: ReactNode;
}

/** A button that says what is chosen, and opens the list to choose another under it. */
export function PickField(props: PickFieldProps) {
  const { label, chosen, describedBy, isDisabled, children } = props;
  const { button, isOpen, toggle, close } = props.pick;
  const id = useId();
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key !== "Escape") return;
    // Escape closes the list alone, and not the dialog it is in.
    event.stopPropagation();
    close();
  };
  return (
    <>
      <span aria-hidden="true" className="start-agent-label">
        {label}
      </span>
      <Button
        ref={button}
        aria-expanded={isOpen}
        {...(isOpen ? { "aria-controls": id } : {})}
        {...(describedBy === undefined ? {} : { "aria-describedby": describedBy })}
        isDisabled={isDisabled}
        onPress={toggle}
      >
        <span className="visually-hidden">{label}: </span>
        <span className="start-agent-chosen">{chosen}</span>
        <Icon name="chevron-down" size="sm" />
      </Button>
      {isOpen && !isDisabled && (
        <div id={id} className="start-agent-choices" onKeyDown={onKeyDown}>
          {children}
        </div>
      )}
    </>
  );
}
