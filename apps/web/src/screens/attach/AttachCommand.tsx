import { Button } from "@bazhen/web-ui/Button.tsx";
import type { FocusEvent } from "react";
import { useHost } from "../../host/hooks.ts";
import { useToast } from "../../shell/toasts.tsx";
import "./attach.css";

/** Selects all of what the keyboard reached. A mouse's focus is left to select what it drags over. */
const selectForKeyboard = ({ currentTarget }: FocusEvent) => {
  if (currentTarget.matches(":focus-visible")) getSelection()?.selectAllChildren(currentTarget);
};

/**
 * The command that opens a terminal in the person's own terminal window, and its Copy. A page with
 * no clipboard, as one served over plain http to another device, has the command alone, which the
 * keyboard reaches and selects whole.
 */
export function AttachCommand({ command }: { command: string }) {
  const host = useHost();
  const { show } = useToast();
  const copy = () =>
    host.copy(command).then(
      () => show("Copied the attach command."),
      () =>
        show("The attach command wasn't copied.", {
          failure: true,
          detail: "Select it in Details and copy it from there.",
        }),
    );
  return (
    <div className="attach-line">
      <code
        className="attach-command"
        role="textbox"
        aria-readonly="true"
        aria-label="Attach command"
        tabIndex={0}
        onFocus={selectForKeyboard}
      >
        {command}
      </code>
      {host.capabilities.has("copy") && (
        <Button size="sm" aria-label="Copy the attach command" onPress={() => void copy()}>
          Copy
        </Button>
      )}
    </div>
  );
}
