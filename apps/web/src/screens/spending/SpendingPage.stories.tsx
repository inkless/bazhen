import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { EVERY } from "../../shell/project.tsx";
import { aProject, noProject } from "../../shell/projects.fixture.ts";
import { WayBack } from "../../shell/WayBack.tsx";
import { WEEK, daysOf, spender, spent, spentIn } from "../../subjects/spending.fixture.ts";
import type { ReadSpending, Spending } from "../../subjects/spending.ts";
import type { SpendingChoices } from "./choices.tsx";
import { SpendingPage } from "./SpendingPage.tsx";

export default { title: "Spending", component: SpendingPage } satisfies StoryMeta;

const LONG = "a-project-whose-folder-has-a-name-far-too-long-for-the-line-of-a-phone";
const PROJECTS = [aProject("larkspur"), aProject("quince"), aProject(LONG), noProject()];

type ShownProps = Partial<ReadSpending> & Partial<Omit<SpendingChoices, "choose">>;

const Shown = ({ spending = null, failed = null, ...chosen }: ShownProps) => (
  <div style={{ display: "flex", flexDirection: "column", height: "100vh" }}>
    <SpendingPage
      read={{ spending, failed }}
      choices={{ days: 7, project: EVERY.id, isAll: false, choose: () => undefined, ...chosen }}
      projects={PROJECTS}
      back={<WayBack to={{ name: "settings" }}>Settings</WayBack>}
      onRetry={() => undefined}
    />
  </div>
);

/** A week of agents of every kind: with dollars, with tokens, gone, and one that doesn't tell. */
export const Week = () => <Shown spending={WEEK} />;

/** Large amounts and long names, more agents than are listed. */
export const Large = () => (
  <Shown
    spending={{
      total: spent(14_820, 98_400_000),
      days: daysOf([2310, 1980, 1240, 2875, 1105, 2410, 2900].map((dollars) => spent(dollars))),
      projects: [
        spentIn(LONG, 212, spent(14_120, 98_400_000), { unknown: 14, spentNothing: 31 }),
        spentIn("quince", 18, spent(700)),
      ],
      agents: [
        spender(1, "an-agent-with-a-name-as-long-as-anyone-would-ever-type-for-one", spent(3120), {
          project: LONG,
        }),
        spender(2, "LK-214", spent(1240), { state: "closed" }),
        spender(3, "LK-230", spent(0, 98_400_000), { harness: "codex", state: "failed" }),
      ],
      agentCount: 230,
    }}
  />
);

const MONTH: Spending = {
  ...WEEK,
  total: spent(2214),
  projects: [spentIn("larkspur", 41, spent(1720)), spentIn("quince", 12, spent(494))],
  agents: [
    spender(1, "lark-lead", spent(640)),
    spender(2, "LK-198", spent(311), { state: "closed" }),
    spender(3, "quince-lead", spent(287), { project: "quince" }),
  ],
  agentCount: 53,
  days: daysOf(
    [
      41, 88, 102, 12, 0, 0, 64, 97, 143, 120, 36, 4, 0.5, 71, 66, 158, 149, 22, 0, 9, 84, 132, 210,
      88, 17, 12, 96, 171, 125, 96,
    ].map((dollars) => spent(dollars)),
  ),
};

/** 30 days, with the highest and today said over the bars. */
export const Month = () => <Shown spending={MONTH} days={30} />;

/** Today, which has no bars, of one project alone. */
export const Today = () => (
  <Shown
    spending={{
      total: spent(111),
      days: WEEK.days.slice(-1),
      projects: [spentIn("larkspur", 2, spent(111))],
      agents: [spender(1, "lark-lead", spent(69)), spender(4, "LK-221", spent(42))],
      agentCount: 2,
    }}
    days={1}
    project="proj-larkspur"
  />
);

/** Agents that tell tokens alone. */
export const Tokens = () => (
  <Shown
    spending={{
      total: spent(0, 3_900_000),
      days: daysOf([0, 0, 210_000, 0, 1_400_000, 1_900_000, 390_000].map((n) => spent(0, n))),
      projects: [spentIn("larkspur", 2, spent(0, 3_900_000))],
      agents: [
        spender(1, "LK-230", spent(0, 2_800_000), { harness: "codex" }),
        spender(2, "LK-231", spent(0, 1_100_000), { harness: "codex", state: "closed" }),
      ],
      agentCount: 2,
    }}
  />
);

const QUIET = daysOf(Array.from({ length: 7 }, () => spent(0)));

/** Agents that don't tell what they spend, which isn't nothing. */
export const NotKnown = () => (
  <Shown
    spending={{
      total: spent(0),
      days: QUIET,
      projects: [spentIn("larkspur", 1, spent(0), { unknown: 1 })],
      agents: [spender(1, "LK-231", null, { harness: "opencode" })],
      agentCount: 1,
    }}
  />
);

export const Nothing = () => (
  <Shown spending={{ total: spent(0), days: QUIET, projects: [], agents: [], agentCount: 0 }} />
);

export const Unread = () => <Shown failed={{ why: "couldn't reach the daemon" }} />;
