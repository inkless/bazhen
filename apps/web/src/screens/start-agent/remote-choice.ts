import type { HarnessModel, RemoteSession } from "@bazhen/protocol/web";
import { useState } from "react";
import {
  type Answered,
  type Asking,
  useRemoteModels,
  useRemoteSessions,
} from "../../subjects/elsewhere.ts";
import type { AgentLaunch } from "../../subjects/launch.ts";
import { refusalOf } from "../../subjects/refusal.ts";
import { droppedEffort, effortsOf, usedOf } from "./efforts.ts";
import type { StartWith } from "./start-with.ts";

/** Whether the agent begins a session on the other computer, or goes on with one there. */
export type RemoteTab = "new" | "existing";

interface Picks {
  readonly tab: RemoteTab;
  /** The digest of the launcher as it was when the person had it connect. */
  readonly connected: string | null;
  /** The folder typed or picked; null for that of the newest session there. */
  readonly folder: string | null;
  /** The model picked by its id; null for the launcher's, or else the other computer's own. */
  readonly model: string | null;
  readonly effort: string | null;
  readonly search: string;
  readonly session: RemoteSession | null;
}

const FRESH: Picks = {
  tab: "new",
  connected: null,
  folder: null,
  model: null,
  effort: null,
  search: "",
  session: null,
};

/** The sessions whose titles have `words`, of those read before: shown while they are searched for. */
const already = (all: readonly RemoteSession[], words: string) =>
  all.filter(({ title }) => title.toLowerCase().includes(words.toLowerCase()));

/** Whether the daemon said that there is no way to the other computer now. */
const isAway = ({ read }: Asking<unknown>) =>
  read.status === "failed" && refusalOf(read.error).code === "not_connected";

const foundIn = <T>(read: Answered<T>): T | null => (read.status === "ready" ? read.found : null);

/** What a start through a launcher of another computer is asked with, and what is there. */
export interface RemoteChoice extends Omit<Picks, "connected" | "folder" | "effort"> {
  /** Whether the person said yes to the launcher's command, so that it may be run to look. */
  readonly isConnected: boolean;
  /** What was asked last for which there was no way there; null while there is one. */
  readonly away: Asking<unknown> | null;
  /** Asks the other computer again for all that is shown of it. */
  readonly askAgain: () => void;
  readonly folder: string;
  readonly effort: string | null;
  /** The sessions that match the search, those known so far while it is asked. */
  readonly sessions: readonly RemoteSession[];
  /** When they were read; 0 before any were. */
  readonly readAt: number;
  /** Where the sessions there are, the newest's first. */
  readonly repositories: readonly string[];
  /** The list that is shown, as it is being read. */
  readonly listing: Asking<unknown>;
  readonly models: Asking<{ readonly models: readonly HarnessModel[] }>;
  /** The efforts of the model a start would be on; where that isn't known, the one picked alone. */
  readonly efforts: readonly string[];
  /** Says that the effort picked isn't used, and why; null while it is. */
  readonly dropped: string | null;
  /** What it adds to a launch; null while there is not enough to start on. */
  readonly launch: Pick<AgentLaunch, "remote" | "model" | "effort"> | null;
  readonly change: (picks: Partial<Picks>) => void;
}

/** What is picked for a start with `startWith` on another computer; null for one that starts here. */
export function useRemoteChoice(startWith: StartWith, isOpen: boolean): RemoteChoice | null {
  const { id, launcher, problem } = startWith;
  const [kept, setKept] = useState({ of: id, picks: FRESH });
  // Each launcher leads to a computer of its own, so what was picked holds for its own alone.
  const picks = kept.of === id ? kept.picks : FRESH;
  const isRemote = launcher?.remote === true && problem === null;
  const digest = launcher?.digest ?? null;
  const isConnected =
    isRemote && digest !== null && (launcher.started === "yes" || picks.connected === digest);
  const way = isOpen && isConnected ? { name: launcher.name, digest } : null;
  const { tab, search, session, model } = picks;
  const words = search.trim();
  const all = useRemoteSessions(way, "");
  const matching = useRemoteSessions(words === "" ? null : way, words);
  const known = foundIn(all.read);
  const folder = picks.folder ?? known?.repositories[0] ?? "";
  const isPath = folder.startsWith("/");
  const models = useRemoteModels(tab === "new" && isPath ? way : null, folder);
  if (!isRemote) return null;
  const start = { startWith, model, isContinued: false };
  const listed = models.read;
  const offered = effortsOf(
    start,
    listed.status === "ready" ? { status: "ready", models: listed.found.models } : listed,
  );
  const effort = usedOf(picks.effort, offered);
  const away = [all, matching, models].find(isAway) ?? null;
  const begins = isPath && {
    remote: { folder },
    ...(model === null ? {} : { model }),
    ...(effort === null ? {} : { effort }),
  };
  const goesOn = session !== null && { remote: { session: session.id } };
  return {
    ...picks,
    isConnected,
    away,
    askAgain: () => {
      for (const asking of [all, matching, models]) asking.askAgain();
    },
    folder,
    effort,
    sessions:
      words === ""
        ? (known?.sessions ?? [])
        : (foundIn(matching.read)?.sessions ?? already(known?.sessions ?? [], words)),
    readAt: Math.max(
      ...[all, matching].map(({ read }) => (read.status === "ready" ? read.readAt : 0)),
    ),
    repositories: known?.repositories ?? [],
    listing: words === "" ? all : matching,
    models,
    // One picked is there whatever is known, so what shows is what a start asks for.
    efforts: offered?.efforts ?? (effort === null ? [] : [effort]),
    dropped: tab === "new" ? droppedEffort(picks.effort, offered, start, model) : null,
    launch: (isConnected && away === null && (tab === "new" ? begins : goesOn)) || null,
    change: (picked) =>
      setKept((now) => ({ of: id, picks: { ...(now.of === id ? now.picks : FRESH), ...picked } })),
  };
}
