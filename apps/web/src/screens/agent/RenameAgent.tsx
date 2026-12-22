import { AgentName, type HarnessId } from "@bazhen/protocol/web";
import { type Checked, Rename, type RenameProps } from "../rename/Rename.tsx";

export type RenameAgentProps = Pick<RenameProps<string>, "name" | "onRename"> & {
  harness: HarnessId;
};

function check(typed: string): Checked<string> {
  const asked = AgentName.safeParse(typed);
  if (asked.success) return { name: asked.data };
  return { problem: asked.error.issues[0]?.message ?? "That isn't a name an agent can have." };
}

/** An agent's name and its Rename. */
export function RenameAgent({ name, harness, onRename }: RenameAgentProps) {
  const note =
    harness === "claude-code"
      ? "Its Claude Code session keeps the old name until it next starts."
      : undefined;
  return (
    <Rename name={name} label="Rename the agent" check={check} note={note} onRename={onRename}>
      <span className="agent-name-shown">{name}</span>
    </Rename>
  );
}
