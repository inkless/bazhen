import { EmptyState } from "@bazhen/web-ui/EmptyState.tsx";
import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { RouteLink } from "../../shell/router.tsx";
import { useAgent } from "../../subjects/agent.ts";
import { AgentWell } from "./AgentWell.tsx";
import { isMissing, openTerminal, summaryOf } from "./agent.ts";

const UNREADABLE = "This page can't read what the daemon says of this agent.";

/** The agent of `id`: its head and its terminal, live. */
export function AgentScreen({ id }: { id: string }) {
  const live = useAgent(id);
  if (live.status === "loading") return <Skeleton label="Loading the agent" />;
  const problem = live.status === "error" ? live.error : null;
  if (problem !== null && isMissing(problem.code)) {
    return (
      <EmptyState title="There's no such agent.">
        <RouteLink to={{ name: "needs-you" }}>Go to Needs you</RouteLink>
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
      <AgentWell
        agent={summaryOf({ ...live.data, card })}
        theme={card.theme}
        terminal={openTerminal(card)}
      />
    </>
  );
}
