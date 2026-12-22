import { ago, openShell } from "../shells/shells.fixture.ts";
import type { DockedShell } from "./dock-shells.ts";

/** A shell beside the agent at its prompt, or what `over` makes of it. */
export const dockedShell = (id: string, over: Partial<DockedShell> = {}): DockedShell => ({
  ...openShell({ id, label: id, linkedAgentId: "agent_1" }),
  foreground: null,
  ...over,
});

/** One running `command`. */
export const busyShell = (
  id: string,
  command: string,
  over: Partial<DockedShell> = {},
): DockedShell => dockedShell(id, { busy: true, foreground: { command, since: ago(60) }, ...over });

/** On a holder no longer served, so it runs with no terminal to draw. */
export const UNSERVED = { needsRestart: { holderPid: null, served: false } } as const;
