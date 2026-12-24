import { EmptyState } from "@bazhen/web-ui/EmptyState.tsx";
import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { DetailsButton } from "../../shell/DetailsButton.tsx";
import { RouteLink } from "../../shell/router.tsx";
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
      <EmptyState title="There's no such agent.">
        <RouteLink to={{ name: "needs-you" }}>Go to Needs you</RouteLink> <DetailsButton />
      </EmptyState>
    );
  }
  const card = live.data?.card ?? null;
  if (live.data === undefined || card === null) {
    return <ErrorState message={problem?.message ?? UNREADABLE} />;
  }
  return (
    <>
      {problem !== null && <ErrorState message={problem.message} />}
      <AgentRoom agent={{ ...live.data, card }} size={size} now={now} />
    </>
  );
}
