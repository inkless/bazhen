import { Button } from "@bazhen/web-ui/Button.tsx";
import type { FocusEvent } from "react";
import { useHost } from "../host/hooks.ts";
import { useToast } from "./toasts.tsx";
import "./command-to-copy.css";

/** Selects all of what the keyboard reached. A mouse's focus is left to select what it drags over. */
const selectForKeyboard = ({ currentTarget }: FocusEvent) => {
  if (currentTarget.matches(":focus-visible")) getSelection()?.selectAllChildren(currentTarget);
};

export interface CommandToCopyProps {
  readonly command: string;
  /** What it is, as "attach command". */
  readonly name: string;
  /** Where a person who couldn't copy it finds it to select. */
  readonly place: string;
  /** Whether a press of Copy leaves the cursor where it is, as in a terminal. */
  readonly keepsFocus?: boolean;
}

/**
 * A command for the person's own terminal window, and its Copy. A page with no clipboard, as one
 * served over plain http to another device, has the command alone, which the keyboard reaches and
 * selects whole.
 */
export function CommandToCopy({ command, name, place, keepsFocus = false }: CommandToCopyProps) {
  const host = useHost();
  const { show } = useToast();
  const copy = () =>
    host.copy(command).then(
      () => show(`Copied the ${name}.`),
      () =>
        show(`The ${name} wasn't copied.`, {
          failure: true,
          detail: `Select it in ${place} and copy it from there.`,
        }),
    );
  return (
    <div className="command-line">
      <code
        className="command-to-copy"
        role="textbox"
        aria-readonly="true"
        aria-label={`${name.slice(0, 1).toUpperCase()}${name.slice(1)}`}
        tabIndex={0}
        onFocus={selectForKeyboard}
      >
        {command}
      </code>
      {host.capabilities.has("copy") && (
        <Button
          size="sm"
          aria-label={`Copy the ${name}`}
          preventFocusOnPress={keepsFocus}
          onPress={() => void copy()}
        >
          Copy
        </Button>
      )}
    </div>
  );
}
