import { CommandPalette } from "@bazhen/web-ui/CommandPalette.tsx";
import { useAppKeyHandlers } from "../keys/AppKeys.tsx";
import { APP_KEY_TABLE } from "../keys/table.ts";
import { navigate } from "../router.tsx";
import { type GoToAgent, type GoToShell, GO_TO_SCOPES, goToResults, targetOf } from "./sources.ts";

export interface GoToProps {
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
  /** Closes Go to before a pick is done, giving focus back to what had it at opening. */
  close: () => void;
  agents: readonly GoToAgent[];
  shells: readonly GoToShell[];
  /** Draw chords for Apple's keyboards; the device's own by default. */
  apple?: boolean;
}

/**
 * Go to: the agents, the shells and the actions the app can do now, searched from one field. A
 * pick closes it, then goes where it names, or does the action as its key would.
 */
export function GoTo({ isOpen, onOpenChange, close, agents, shells, apple }: GoToProps) {
  const handlers = useAppKeyHandlers();
  const actions = new Set(
    APP_KEY_TABLE.map((row) => row.action).filter((a) => handlers?.handler(a) !== undefined),
  );
  const sources = { agents, shells, actions };
  return (
    <CommandPalette
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      label="Go to"
      scopes={GO_TO_SCOPES}
      results={(query, scope) => goToResults(sources, query, scope)}
      onAction={(id) => {
        const target = targetOf(id, sources);
        close();
        if (target?.kind === "route") navigate(target.route);
        else if (target !== undefined) handlers?.handler(target.action)?.();
      }}
      {...(apple !== undefined && { apple })}
    />
  );
}
