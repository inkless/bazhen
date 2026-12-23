import { Button } from "@bazhen/web-ui/Button.tsx";
import { useHost } from "../../host/hooks.ts";
import { useToast } from "../../shell/toasts.tsx";
import "./attach.css";

/**
 * The command that opens a terminal in the person's own terminal window, and its Copy. A page with
 * no clipboard, as one served over plain http to another device, has the command alone to select.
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
      <code className="attach-command">{command}</code>
      {host.capabilities.has("copy") && (
        <Button size="sm" onPress={() => void copy()}>
          Copy
        </Button>
      )}
    </div>
  );
}
