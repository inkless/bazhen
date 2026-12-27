import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { NoDetails } from "../../shell/frame.ts";
import { PageMessage, WayOut } from "../../shell/PageMessage.tsx";
import { useAgent } from "../../subjects/agent.ts";
import type { SizeClass } from "../../shell/Shell.tsx";
import { AgentRoom } from "./AgentRoom.tsx";
import { isMissing } from "./agent.ts";

const UNREADABLE = "This page can't read what the daemon says of this agent.";

export type AgentScreenProps = {
  id: string;
  /** The window's size, which says whether its shells sit beside it. */
  size: SizeClass;
  /** Pins the clock its shells' waits are counted to. */
  now?: number;
};

/** The agent of `id`: its head, its terminal and its shells, live. */
export function AgentScreen({ id, size, now }: AgentScreenProps) {
  const live = useAgent(id);
  if (live.status === "loading") return <Skeleton label="Loading the agent" />;
  const problem = live.status === "error" ? live.error : null;
  if (problem !== null && isMissing(problem.code)) {
    return (
      <PageMessage title="There's no such agent.">
        <WayOut />
      </PageMessage>
    );
  }
  const why = problem && `Couldn't read the agent: ${problem.message}`;
  const card = live.data?.card ?? null;
  if (live.data === undefined || card === null) {
    return (
      <>
        <NoDetails />
        <ErrorState message={why ?? UNREADABLE} />
      </>
    );
  }
  return (
    <>
      {why !== null && <ErrorState message={why} />}
      <AgentRoom agent={{ ...live.data, card }} size={size} now={now} />
    </>
  );
}
