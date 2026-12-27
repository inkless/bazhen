import type { TerminalState } from "@bazhen/protocol/web";
import type { ReactNode } from "react";
import { AgentLabel } from "../../subjects/agent-name.tsx";
import { RouteLink } from "../../shell/router.tsx";
import { AttachCommand } from "../attach/AttachCommand.tsx";
import { since } from "../fleet/line.ts";
import { Rename } from "../rename/Rename.tsx";
import { CloseShell, type CloseShellProps } from "./CloseShell.tsx";
import { checkShellName } from "./shell-name.ts";
import "../tasks/task-page.css";
import "./shell-details.css";

export type ShellDetailsProps = {
  shell: {
    label: string;
    /** The name it was given, or null for one that goes by its folder. */
    name: string | null;
    state: TerminalState;
    /** What runs in it, or null at its prompt. */
    program: string | null;
    /** The folder it was opened in. */
    cwd: string;
    /** The folder it was last seen in, or null when that isn't known. */
    currentCwd: string | null;
    openedAt: string | null;
    /** Opens it in the person's own terminal window; null when it can't be attached to. */
    attachCommand: string | null;
    /** The agent it was opened beside, or null for a standalone one. */
    agent: { id: string; label: string } | null;
  };
  /** The clock how long it has been open is counted to. */
  now: number;
  onClose: CloseShellProps["onClose"];
  /** Asks for the name, or for none; it answers as the shared field says. */
  onRename: (name: string | null) => Promise<string | null>;
};

const Fact = ({ name, children }: { name: string; children: ReactNode }) => (
  <>
    <dt>{name}</dt>
    <dd>{children}</dd>
  </>
);

/** The states the daemon lets a shell be renamed in. */
const RENAMED_IN: ReadonlySet<TerminalState> = new Set(["creating", "running", "lost", "closing"]);

/** What there is to know of a shell, and its Close while it runs; the strip offers what else can be done. */
export function ShellDetails({ shell, now, onClose, onRename }: ShellDetailsProps) {
  const { agent, attachCommand, cwd, openedAt } = shell;
  const at = shell.currentCwd ?? cwd;
  const label = <p className="shell-details-name">{shell.label}</p>;
  const running = shell.state === "running";
  return (
    <section className="shell-details" aria-label={shell.label}>
      <h2 className="shell-details-kind">
        {agent === null ? "Standalone shell" : "An agent's shell"}
      </h2>
      {RENAMED_IN.has(shell.state) ? (
        <Rename
          name={shell.name ?? ""}
          label="Rename the shell"
          check={checkShellName}
          note="With no name, it goes by its folder."
          onRename={onRename}
        >
          {label}
        </Rename>
      ) : (
        label
      )}
      <dl>
        <Fact name="Directory">
          <span className="shell-details-path">{at}</span>
        </Fact>
        {at !== cwd && (
          <Fact name="Opened in">
            <span className="shell-details-path">{cwd}</span>
          </Fact>
        )}
        {attachCommand !== null && (
          <Fact name="Attach">
            <AttachCommand command={attachCommand} />
          </Fact>
        )}
        {running && <Fact name="Running">{shell.program ?? "Nothing, it's at its prompt"}</Fact>}
        {openedAt !== null && <Fact name="Open for">{since(openedAt, now)}</Fact>}
        <Fact name="Agent">
          {agent === null ? (
            "None. It belongs to no task, and outlives tabs, devices and daemon restarts."
          ) : (
            <RouteLink to={{ name: "agent", id: agent.id }} className="task-link">
              <AgentLabel label={agent.label} />
            </RouteLink>
          )}
        </Fact>
      </dl>
      {running && <CloseShell label={shell.label} program={shell.program} onClose={onClose} />}
    </section>
  );
}
