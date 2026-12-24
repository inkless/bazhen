import { EmptyState } from "@bazhen/web-ui/EmptyState.tsx";
import { DetailsButton } from "../../shell/DetailsButton.tsx";
import { RouteLink } from "../../shell/router.tsx";
import { TerminalHead } from "../terminal-head/TerminalHead.tsx";
import type { OpenShell } from "./notice.ts";
import { ShellPane, type ShellPaneProps } from "./ShellPane.tsx";

export type ShellScreenProps = Omit<ShellPaneProps, "shell" | "head" | "children"> & {
  /** Null once it is closed, or for an address that names none. */
  shell: OpenShell | null;
};

/** An open shell: its head, what is wrong with it and what can be done, and its terminal. */
export function ShellScreen({ shell, ...pane }: ShellScreenProps) {
  if (shell === null) {
    return (
      <EmptyState title="This shell is closed.">
        <RouteLink to={{ name: "needs-you" }}>Go to Needs you</RouteLink>
      </EmptyState>
    );
  }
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
