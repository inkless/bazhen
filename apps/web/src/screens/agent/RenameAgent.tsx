import { AgentName, type HarnessId } from "@bazhen/protocol/web";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { RemoteTag } from "../../subjects/RemoteTag.tsx";
import { AgentLabel } from "../../subjects/agent-name.tsx";
import { type Checked, Rename, RenameForm, type RenameProps } from "../rename/Rename.tsx";

export type RenameAgentProps = Pick<RenameProps<string>, "name" | "onRename"> & {
  harness: HarnessId;
};

/** Reads what was typed as an agent's name, less an `@` before it, or says why it can't be one. */
export function checkAgentName(typed: string): Checked<string> {
  const asked = AgentName.safeParse(typed.replace(/^@/, ""));
  if (asked.success) return { name: asked.data };
  return { problem: asked.error.issues[0]?.message ?? "That isn't a name an agent can have." };
}

/** What both ways to rename an agent hand the form. */
const formOf = ({ name, harness, onRename }: RenameAgentProps) => ({
  name,
  label: "Rename the agent",
  check: checkAgentName,
  note:
    harness === "claude-code"
      ? "Its Claude Code session keeps the old name until it next starts."
      : undefined,
  onRename,
});

export type PinProps = { pinned: boolean | undefined; onPin: (pinned: boolean) => void };

/** What an agent is called, whether it works on another computer, its Rename, and its Pin or Unpin. */
export function RenameAgent({
  called,
  pinned,
  onPin,
  isRemote,
  ...props
}: RenameAgentProps & PinProps & { called: string; isRemote: boolean }) {
  const pin = pinned !== undefined && (
    <Button size="sm" onPress={() => onPin(!pinned)}>
      {pinned ? "Unpin" : "Pin"}
    </Button>
  );
  return (
    <Rename {...formOf(props)} beside={pin}>
      <span className="agent-name-shown">
        <AgentLabel label={called} />
      </span>
      {isRemote && <RemoteTag />}
    </Rename>
  );
}

/** The form alone, for a place that opens it by a key. */
export function RenameAgentForm({ onDone, ...props }: RenameAgentProps & { onDone: () => void }) {
  return <RenameForm {...formOf(props)} onDone={onDone} />;
}
