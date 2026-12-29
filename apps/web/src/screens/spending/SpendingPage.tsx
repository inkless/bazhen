import { Button } from "@bazhen/web-ui/Button.tsx";
import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Meter } from "@bazhen/web-ui/Meter.tsx";
import { SegmentedControl } from "@bazhen/web-ui/SegmentedControl.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import type { ReactNode } from "react";
import { EVERY, projectName } from "../../shell/project.tsx";
import { RouteLink } from "../../shell/router.tsx";
import { AgentLabel, atName, shortId } from "../../subjects/agent-name.tsx";
import type {
  ReadSpending,
  Spending,
  SpendingAgent,
  SpendingAmount,
  SpendingProject,
} from "../../subjects/spending.ts";
import { harnessName } from "../agent/agent.ts";
import { lampOf } from "../fleet/line.ts";
import { ListPage, ListSection } from "../list/ListPage.tsx";
import { ProjectSwitch, type ProjectSwitchProps } from "../list/ProjectSwitch.tsx";
import type { SpendingChoices } from "./choices.tsx";
import { DayBars } from "./DayBars.tsx";
import {
  agentsIn,
  amountIn,
  figureOf,
  headlineOf,
  isUnknown,
  notesOf,
  type Unit,
  unitOf,
} from "./words.ts";
import "./spending.css";

/** How many agents are listed at first, and once the person asks for all: the most the daemon lists. */
export const FIRST_AGENTS = 10;
export const MOST_AGENTS = 500;

const DAYS = [
  { id: "1", label: "Today", days: 1 },
  { id: "7", label: "7 days", days: 7 },
  { id: "30", label: "30 days", days: 30 },
] as const;

/** The days read, as a sentence ends with them. */
export const whenOf = ({ days }: Pick<Spending, "days">) =>
  days.length === 1 ? "today" : `in ${days.length} days`;

export interface SpendingPageProps {
  readonly read: ReadSpending;
  readonly choices: SpendingChoices;
  /** The projects to choose from, and No project, in the person's order. */
  readonly projects: readonly (ProjectSwitchProps["projects"][number] & {
    readonly isNone: boolean;
  })[];
  readonly back: ReactNode;
  readonly onRetry: () => void;
}

/** What agents spent, by day, project and agent, the most first. */
export function SpendingPage({ read, choices, projects, back, onRetry }: SpendingPageProps) {
  const { spending, failed } = read;
  const { days, project, isAll, choose } = choices;
  return (
    <ListPage
      title="Spending"
      sections="What agents spent"
      data-project="still"
      back={back}
      choice={
        <>
          <SegmentedControl
            mode="radio"
            label="Days"
            items={DAYS}
            selected={DAYS.find((one) => one.days === days)?.id ?? "7"}
            onSelect={(id) => choose({ days: DAYS.find((one) => one.id === id)?.days ?? days })}
          />
          <ProjectSwitch
            projects={projects}
            selected={project}
            onSelect={(id) => choose({ project: id })}
          />
        </>
      }
    >
      {failed !== null && (
        <ErrorState message={`Couldn't read what agents spent: ${failed.why}`} onRetry={onRetry} />
      )}
      {spending === null && failed === null && <Skeleton label="Loading what agents spent" />}
      {spending !== null && (
        <Shown
          spending={spending}
          projects={projects}
          isNarrowed={project !== EVERY.id}
          isAll={isAll}
          choose={choose}
        />
      )}
    </ListPage>
  );
}

interface ShownProps extends Pick<SpendingPageProps, "projects">, Pick<SpendingChoices, "choose"> {
  readonly spending: Spending;
  readonly isNarrowed: boolean;
  readonly isAll: boolean;
}

function Shown({ spending, projects, isNarrowed, isAll, choose }: ShownProps) {
  const { total, days, agents, agentCount } = spending;
  const unit = unitOf(total);
  const most = (all: readonly { readonly spent: SpendingAmount | null }[]) =>
    Math.max(0, ...all.map(({ spent }) => (spent === null ? 0 : amountIn(spent, unit))));
  const [mostOfProjects, mostOfAgents] = [most(spending.projects), most(agents)];
  const more = agentCount - agents.length;
  return (
    <>
      <div className="spending-total">
        <h2>{headlineOf(spending, whenOf(spending))}</h2>
        {notesOf(spending).map((note) => (
          <p key={note}>{note}</p>
        ))}
      </div>
      {days.length > 1 && amountIn(total, unit) > 0 && (
        <ListSection id="spending-days" title="Days">
          <div className="spending-days">
            <DayBars days={days} unit={unit} />
          </div>
        </ListSection>
      )}
      {!isNarrowed && spending.projects.length > 0 && (
        <ListSection id="spending-projects" title="Projects">
          <ul className="spending-rows" aria-labelledby="spending-projects">
            {spending.projects.map((one) => (
              <ProjectRow
                key={one.project ?? "not known"}
                project={one}
                unit={unit}
                most={mostOfProjects}
                listed={projects.find(({ name, isNone }) =>
                  one.project === ""
                    ? isNone
                    : !isNone && name.toLowerCase() === one.project?.toLowerCase(),
                )}
                onPick={(id) => choose({ project: id })}
              />
            ))}
          </ul>
        </ListSection>
      )}
      {agents.length > 0 && (
        <ListSection
          id="spending-agents"
          title="Agents"
          aside="The most first"
          more={
            (isAll || more > 0) && (
              <span className="spending-more">
                <Button variant="link" onPress={() => choose({ isAll: !isAll })}>
                  {isAll ? `Show the first ${FIRST_AGENTS}` : `Show all ${agentCount}`}
                </Button>
              </span>
            )
          }
        >
          <ul className="spending-rows" aria-labelledby="spending-agents">
            {agents.map((agent) => (
              <AgentRow
                key={agent.id}
                agent={agent}
                unit={unit}
                most={mostOfAgents}
                isNarrowed={isNarrowed}
              />
            ))}
          </ul>
          {isAll && more > 0 && <p>{`${more} more spent less.`}</p>}
        </ListSection>
      )}
    </>
  );
}

interface RowProps {
  /** What it is of; the whole row is pressed by it where it leads somewhere. */
  readonly title: ReactNode;
  readonly under: string;
  /** Null where it isn't known, which is never drawn as nothing. */
  readonly spent: SpendingAmount | null;
  readonly unit: Unit;
  /** The most any row of its list has, whose bar is full. */
  readonly most: number;
}

function Row({ title, under, spent, unit, most }: RowProps) {
  const amount = spent === null ? 0 : amountIn(spent, unit);
  return (
    <li className="spending-row">
      {title}
      <span className="spending-under">{under}</span>
      {spent === null || amount === 0 ? (
        <span className="spending-figure">{spent === null ? "not known" : figureOf(spent)}</span>
      ) : (
        <Meter value={(amount / most) * 100} tone="accent" label="Spent" figure={figureOf(spent)} />
      )}
    </li>
  );
}

type ProjectRowProps = Pick<RowProps, "unit" | "most"> & {
  readonly project: SpendingProject;
  /** The one to choose for it; none for a project that is no more. */
  readonly listed: { readonly id: string } | undefined;
  readonly onPick: (id: string) => void;
};

function ProjectRow({ project, listed, onPick, unit, most }: ProjectRowProps) {
  const name = project.project === null ? "Agents that are gone" : projectName(project.project);
  return (
    <Row
      title={
        listed === undefined ? (
          <span className="spending-name">{name}</span>
        ) : (
          <button type="button" className="spending-name" onClick={() => onPick(listed.id)}>
            {name}
          </button>
        )
      }
      under={agentsIn(project, unit)}
      spent={isUnknown(project) ? null : project.spent}
      unit={unit}
      most={most}
    />
  );
}

/** Where an agent stands; that it runs, whatever it does now. */
function standOf(state: SpendingAgent["state"]): string {
  if (state === null) return "gone";
  if (state === "running") return state;
  const nothing = { activity: null, needsYou: false, startPhase: null, remote: false };
  return lampOf({ ...nothing, state }).word;
}

type AgentRowProps = Pick<RowProps, "unit" | "most"> & {
  readonly agent: SpendingAgent;
  /** Whether every agent is of one project, which then goes without saying. */
  readonly isNarrowed: boolean;
};

function AgentRow({ agent, isNarrowed, unit, most }: AgentRowProps) {
  const { id, name, project, harness, state, spent } = agent;
  const label = <AgentLabel label={atName(name ?? shortId(id))} />;
  const place = project === null ? "project not known" : projectName(project);
  return (
    <Row
      title={
        state === null ? (
          <span className="spending-name">{label}</span>
        ) : (
          <RouteLink to={{ name: "agent", id }} className="spending-name">
            {label}
          </RouteLink>
        )
      }
      under={[!isNarrowed && place, harnessName(harness), standOf(state)]
        .filter(Boolean)
        .join(" · ")}
      spent={spent}
      unit={unit}
      most={most}
    />
  );
}
