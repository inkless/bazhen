import { EVERY, useProjects } from "../../shell/project.tsx";
import { useSpending } from "../../subjects/spending.ts";
import { FromLink } from "../FromLink.tsx";
import { useSpendingChoices } from "./choices.tsx";
import { FIRST_AGENTS, MOST_AGENTS, SpendingPage } from "./SpendingPage.tsx";

/** What agents spent, live. */
export function SpendingScreen() {
  const kept = useSpendingChoices();
  const { projects } = useProjects();
  // One that is no more is as none picked, as its switch says.
  const picked = projects.find(({ id }) => id === kept.project);
  const { readAgain, ...read } = useSpending({
    days: kept.days,
    project: picked === undefined ? null : picked.isNone ? "" : picked.name,
    limit: kept.isAll ? MOST_AGENTS : FIRST_AGENTS,
  });
  return (
    <SpendingPage
      read={read}
      choices={{ ...kept, project: picked?.id ?? EVERY.id }}
      projects={projects}
      back={<FromLink />}
      onRetry={readAgain}
    />
  );
}
