import { useAppKey } from "../../shell/keys/AppKeys.tsx";
import { stepThrough } from "../../shell/keys/step.ts";
import { navigate, useRoute } from "../../shell/router.tsx";
import { SHELLS_SHOWN, useShells } from "../../subjects/shells.ts";
import { standaloneGroups } from "./folders.ts";
import { useNewShell } from "./new-shell.ts";

/**
 * The keys that open a standalone shell: its own on every page, and New shell's on any but an
 * agent's, whose room opens one beside the agent with it (AgentRoom.tsx). On a standalone shell's
 * page they also step to the others. It draws nothing, and is apart from the rail so they work
 * while the rail is hidden.
 */
export function ShellKeys() {
  const route = useRoute();
  const { open } = useNewShell();
  useAppKey("shell.standalone", open);
  useAppKey("shell.new", route?.name === "agent" ? undefined : open);
  return route?.name === "shell" ? <ShellSteps shown={route.id} /> : null;
}

/** The keys from the shell `shown` to the one before or after it, in the order the rail lists them. */
function ShellSteps({ shown }: { shown: string }) {
  const live = useShells(SHELLS_SHOWN);
  const { folders = [], shells = [] } = (live.status === "loading" ? undefined : live.data) ?? {};
  const ids = standaloneGroups(folders, shells).flatMap((group) =>
    group.shells.map(({ id }) => id),
  );
  const isAgents = shells.some(({ id, linkedAgentId }) => id === shown && linkedAgentId !== null);
  const step = (by: 1 | -1) => () => {
    const id = stepThrough(ids, shown, by);
    if (id !== undefined) navigate({ name: "shell", id });
  };
  const canStep = !isAgents && ids.some((id) => id !== shown);
  useAppKey("shell.previous", canStep ? step(-1) : undefined);
  useAppKey("shell.next", canStep ? step(1) : undefined);
  return null;
}
