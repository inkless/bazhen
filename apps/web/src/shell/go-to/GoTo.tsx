import { CommandPalette } from "@bazhen/web-ui/CommandPalette.tsx";
import { use, useSyncExternalStore } from "react";
import { DestinationContext, soughtBy } from "../addresses.ts";
import { useAppBindings, useAppKeyHandlers } from "../keys/AppKeys.tsx";
import type { AppKeyHandlers } from "../keys/listen.ts";
import { APP_KEY_TABLE } from "../keys/table.ts";
import type { NamesFound, NamesSought } from "../../subjects/names.ts";
import { searchPath } from "../../subjects/search.ts";
import { isTouch } from "../../terminal/font-size.ts";
import { navigate, useRoute } from "../router.tsx";
import {
  type GoToAgent,
  type GoToProject,
  type GoToShell,
  type GoToTask,
  GO_TO_SCOPES,
  goToResults,
  namesSought,
  targetOf,
} from "./sources.ts";

export interface GoToProps {
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
  /** Closes Go to before a pick is done, giving focus back to what had it at opening. */
  close: () => void;
  agents: readonly GoToAgent[];
  tasks: readonly GoToTask[];
  shells: readonly GoToShell[];
  /** What was found last by its name in the notebook. */
  names: NamesFound | null;
  /** Asks for what is called so there; null for nothing. */
  onNames: (sought: NamesSought | null) => void;
  projects: readonly GoToProject[];
  onProject: (id: string) => void;
  /** Shows the shell `id` in the room of its agent. */
  onShell: (agentId: string, id: string) => void;
  /** Has the Notebook search for `find` once it is opened. */
  onSeek: (find: string) => void;
  /** Draw chords for Apple's keyboards; the device's own by default. */
  apple?: boolean;
}

/** The actions whose keys do something now, comma-joined, so an unchanged list reads as equal. */
const doable = (handlers: AppKeyHandlers | null) =>
  APP_KEY_TABLE.map((row) => row.action)
    .filter((action) => handlers?.handler(action) !== undefined)
    .join(",");

/**
 * Go to: the agents, the tasks, the projects, the shells and the actions the app can do now, and
 * below them what the notebook has by its name, searched from one field. A pick closes it, then goes
 * where it names, switches to its project, or does the action as its key would.
 */
export function GoTo(props: GoToProps) {
  const { isOpen, onOpenChange, close, onProject, onShell, onNames, onSeek, apple } = props;
  const { agents, tasks, shells, names: found, projects } = props;
  const handlers = useAppKeyHandlers();
  const destinationOf = use(DestinationContext);
  const { keys: bindings } = useAppBindings(apple);
  const live = useSyncExternalStore(
    (changed) => handlers?.subscribe(changed) ?? (() => undefined),
    () => doable(handlers),
  );
  const names = live.split(",");
  // Away from an agent New shell opens a standalone one, which is listed as that already.
  const isAgents = useRoute()?.name === "agent";
  const actions = new Set(
    APP_KEY_TABLE.map((row) => row.action).filter(
      (action) => names.includes(action) && (action !== "shell.new" || isAgents),
    ),
  );
  const sources = { agents, tasks, shells, names: found, projects, actions, bindings };
  const wanted = (query: string) => soughtBy(query, destinationOf);
  return (
    <CommandPalette
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      label="Go to"
      scopes={GO_TO_SCOPES}
      results={(query, scope) => goToResults(sources, wanted(query), scope)}
      isWaiting={(query, scope) => {
        const sought = namesSought(wanted(query), scope);
        return sought !== null && found?.path !== searchPath(sought);
      }}
      onSearch={(query, scope) => onNames(namesSought(wanted(query), scope))}
      onAction={(id) => {
        const target = targetOf(id, sources);
        close();
        if (target?.kind === "route") navigate(target.route);
        else if (target?.kind === "project") onProject(target.project.id);
        else if (target?.kind === "shell") onShell(target.agentId, target.id);
        else if (target?.kind === "search") {
          onSeek(target.find);
          navigate({ name: "notebook" });
        }
        // By hand, as the cursor in its field would bring up a keyboard over the page.
        else if ((target?.action === "notebook" || target?.action === "tasks") && isTouch()) {
          navigate({ name: target.action });
        } else if (target !== undefined) handlers?.handler(target.action)?.();
      }}
      {...(apple !== undefined && { apple })}
    />
  );
}
