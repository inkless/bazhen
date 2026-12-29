import { CommandToCopy } from "../../shell/CommandToCopy.tsx";

/** The command that opens a terminal in the person's own terminal window, and its Copy. */
export const AttachCommand = ({ command }: { readonly command: string }) => (
  <CommandToCopy command={command} name="attach command" place="Details" />
);
