import { AGENT_NAME_MAX, AgentName, type HarnessId } from "@bazhen/protocol/web";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { type SubmitEvent, useEffect, useId, useRef, useState } from "react";

export type RenameAgentProps = {
  name: string;
  harness: HarnessId;
  /**
   * Asks for the name, already well formed. It gives null once renamed, or why this name is
   * refused, which is said beside the field; the caller says any other failure itself, and
   * rejects.
   */
  onRename: (name: string) => Promise<string | null>;
};

/** An agent's name and its Rename, which opens a field in the name's place. */
export function RenameAgent(props: RenameAgentProps) {
  const [renaming, setRenaming] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  const refocus = useRef(false);
  useEffect(() => {
    if (renaming || !refocus.current) return;
    refocus.current = false;
    button.current?.focus();
  }, [renaming]);
  if (renaming) {
    const done = () => {
      refocus.current = true;
      setRenaming(false);
    };
    return <RenameForm {...props} onDone={done} />;
  }
  return (
    <span className="agent-name">
      <span className="agent-name-shown">{props.name}</span>
      <Button ref={button} size="sm" onPress={() => setRenaming(true)}>
        Rename
      </Button>
    </span>
  );
}

function RenameForm({
  name: current,
  harness,
  onRename,
  onDone,
}: RenameAgentProps & { onDone: () => void }) {
  const [name, setName] = useState(current);
  const [problem, setProblem] = useState<string | null>(null);
  const [pending, setPending] = useState(false);
  const field = useRef<HTMLInputElement>(null);
  const id = useId();
  useEffect(() => field.current?.focus(), []);

  const save = (event: SubmitEvent) => {
    event.preventDefault();
    if (pending) return;
    const asked = AgentName.safeParse(name.trim());
    if (name.trim() === current) {
      onDone();
      return;
    }
    if (!asked.success) {
      setProblem(asked.error.issues[0]?.message ?? "That isn't a name an agent can have.");
      return;
    }
    setPending(true);
    onRename(asked.data).then(
      (refused) => {
        setPending(false);
        if (refused === null) onDone();
        else setProblem(refused);
      },
      () => setPending(false),
    );
  };

  return (
    <form className="agent-rename" aria-label="Rename the agent" onSubmit={save}>
      <input
        ref={field}
        aria-label="Name"
        value={name}
        maxLength={AGENT_NAME_MAX}
        aria-invalid={problem !== null}
        aria-describedby={problem === null ? undefined : id}
        autoCapitalize="off"
        autoCorrect="off"
        spellCheck={false}
        onChange={(event) => {
          setName(event.target.value);
          setProblem(null);
        }}
      />
      <Button type="submit" size="sm" variant="primary" isPending={pending}>
        Save
      </Button>
      <Button size="sm" isDisabled={pending} onPress={onDone}>
        Cancel
      </Button>
      {problem !== null && (
        <p id={id} className="agent-rename-problem" role="alert">
          {problem}
        </p>
      )}
      {harness === "claude-code" && (
        <p className="agent-note">
          Its Claude Code session keeps the old name until it next starts.
        </p>
      )}
    </form>
  );
}
