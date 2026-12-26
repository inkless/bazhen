import { DetailsButton } from "../../shell/DetailsButton.tsx";
import { TerminalHead } from "../terminal-head/TerminalHead.tsx";
import type { OpenShell } from "./notice.ts";
import { ShellPane, type ShellPaneProps } from "./ShellPane.tsx";

export type ShellScreenProps = Omit<ShellPaneProps, "shell" | "head" | "children"> & {
  shell: OpenShell;
};

/** An open shell: its head, what is wrong with it and what can be done, and its terminal. */
export function ShellScreen({ shell, ...pane }: ShellScreenProps) {
  const whose = shell.linkedAgentId === null ? "Standalone shell" : "An agent's shell";
  const head: ShellPaneProps["head"] = ({ lamp, word }, driven) => (
    <TerminalHead
      lamp={lamp}
      word={word}
      name={shell.label}
      subtitle={`${whose} · ${shell.cwd}`}
      driven={driven}
      action={<DetailsButton />}
    />
  );
  return <ShellPane {...pane} shell={shell} head={head} />;
}
