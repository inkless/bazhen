// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { HostContext } from "../../host/hooks.ts";
import { fakeHost } from "../../host/host.fixture.ts";
import { ProjectsProvider } from "../../shell/project.tsx";
import { projectsBody, rowsBody } from "../../shell/projects.fixture.ts";
import { WEEK, daysOf, spender, spent, spentIn } from "../../subjects/spending.fixture.ts";
import type { Spending } from "../../subjects/spending.ts";
import { fakeSubjects, wireId } from "../../subjects/subjects.fixture.ts";
import { SpendingChoicesProvider } from "./choices.tsx";
import { SpendingScreen } from "./SpendingScreen.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
beforeEach(() => window.history.replaceState(null, "", "/spending"));
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 0)));

const QUERY = "/v1/spending?";

/** The page over a daemon that answers what is asked as `answers` say, by its query, or else with `usual`. */
async function open(usual: unknown = WEEK, answers: Readonly<Record<string, unknown>> = {}) {
  const answer = (path: string) => answers[path.replace(QUERY, "")] ?? usual;
  const { Provide, sent } = fakeSubjects(answer, ({ view }) => {
    if (view === "agents") return { body: projectsBody([["larkspur", [1]]]) };
    return { body: rowsBody([[1, "larkspur"], [2, "Quince"], "none"]) };
  });
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const draw = (isOpen: boolean) => {
    const page = isOpen ? createElement(SpendingScreen) : null;
    const kept = createElement(SpendingChoicesProvider, null, page);
    const over = createElement(Provide, null, createElement(ProjectsProvider, null, kept));
    act(() => root.render(createElement(HostContext, { value: fakeHost().host }, over)));
    return settle();
  };
  await draw(true);
  const asked = () =>
    sent.flatMap((one) =>
      one.type === "get" && one.path.startsWith(QUERY) ? [one.path.replace(QUERY, "")] : [],
    );
  return { draw, asked };
}

const texts = (selector: string) =>
  [...document.querySelectorAll(selector)].map(({ textContent }) => textContent);
const headings = () => texts("h2");
/** Each row of the list headed `id`: its name, what is said of it, and its amount. */
const rows = (id: string) =>
  [...document.querySelectorAll(`[aria-labelledby="${id}"] > li`)].map((row) =>
    [".spending-name", ".spending-under", ".meter-figure, .spending-figure"].map((part) =>
      row.querySelector(part)?.textContent?.replace("agent @", "@"),
    ),
  );
const press = async (text: string) => {
  const found = [...document.querySelectorAll<HTMLElement>("button, label")].find(
    ({ textContent }) => textContent === text,
  );
  if (found === undefined) throw new Error(`nothing says ${text}`);
  act(() => (found.querySelector("input") ?? found).click());
  await settle();
};

const range = () => {
  const found = document.querySelector<HTMLInputElement>('input[type="range"]');
  if (found === null) throw new Error("no range lies over the days");
  return found;
};
/** What is said of the day the range is at: to a reader, and over the bars. */
const saidOfDay = () => [range().getAttribute("aria-valuetext"), ...texts(".day-bars-said > span")];
/** Moves the range to the `n`th day, as an arrow key does. */
const moveTo = (n: number) =>
  act(() => {
    // Past React's own setter, which would take it for no change.
    Reflect.set(HTMLInputElement.prototype, "value", String(n), range());
    range().dispatchEvent(new Event("input", { bubbles: true }));
  });

describe("what agents spent", () => {
  it("is said for 7 days at first: the total, each day, project and agent", async () => {
    const { asked } = await open();
    expect(asked()).toEqual(["days=7&limit=10"]);
    expect(headings()).toEqual(["About $428 in 7 days", "Days", "Projects", "Agents"]);
    expect(texts(".day-bars > li")).toEqual([
      "$0Tue 22",
      "<$1Wed 23",
      "$38Thu 24",
      "$12Fri 25",
      "$96Sat 26",
      "$171Sun 27",
      "$111Today",
    ]);
    expect(rows("spending-projects")).toEqual([
      [
        "larkspur",
        "5 agents, 1 of them not known, 3 more spent nothing · also 1.1M tokens",
        "$381",
      ],
      ["Agents that are gone", "2 agents, their project isn’t known", "$43"],
      ["No project", "1 agent", "$4"],
      ["quince", "1 agent", "under $1"],
    ]);
  });

  it("says tokens for an agent without dollars, and never $0 for one that isn't known", async () => {
    await open();
    expect(rows("spending-agents").slice(1)).toEqual([
      ["@LK-214", "larkspur · Claude Code · closed", "$127"],
      ["@LK-209", "project not known · Claude Code · gone", "$43"],
      ["@LK-221", "larkspur · Claude Code · running", "$42"],
      ["@scratch", "No project · Claude Code · running", "$4"],
      ["@QN-7", "quince · Claude Code · running", "under $1"],
      ["@LK-230", "larkspur · Codex · running", "1.1M tokens"],
      ["@LK-231", "larkspur · opencode · running", "not known"],
    ]);
  });

  it("leads to each agent but one that is gone", async () => {
    await open();
    const links = [...document.querySelectorAll<HTMLAnchorElement>(".spending-row a")];
    expect(links.map((link) => link.getAttribute("href"))).toEqual(
      [1, 2, 4, 5, 6, 7, 8].map((n) => `/agents/${wireId("agent", n)}`),
    );
  });

  it("is of the project pressed alone, in any case, and stays so when the page is come back to", async () => {
    const { draw, asked } = await open();
    await press("quince");
    expect(headings()).toEqual(["About $428 in 7 days", "Days", "Agents"]);
    expect(rows("spending-agents")[0]?.[1]).toBe("Claude Code · running");
    await draw(false);
    await draw(true);
    expect(asked()).toEqual([
      "days=7&limit=10",
      "days=7&limit=10&project=Quince",
      "days=7&limit=10&project=Quince",
    ]);
  });

  it("is of the agents in no project once that is pressed, and of none that are gone", async () => {
    const { asked } = await open();
    expect(texts("button.spending-name")).toEqual(["larkspur", "No project", "quince"]);
    await press("No project");
    expect(asked().at(-1)).toBe("days=7&limit=10&project=");
  });

  it("is of today without bars, and of 30 days with one amount said at a time", async () => {
    const many = Array.from({ length: 30 }, (_, n) => spent(n)).with(12, spent(90));
    const { asked } = await open(WEEK, {
      "days=1&limit=10": { ...WEEK, days: WEEK.days.slice(-1) },
      "days=30&limit=10": { ...WEEK, days: daysOf(many) },
    });
    await press("Today");
    expect(headings()).toEqual(["About $428 today", "Projects", "Agents"]);
    await press("30 days");
    expect(asked().slice(1)).toEqual(["days=1&limit=10", "days=30&limit=10"]);
    expect(texts(".day-bars-said > span")).toEqual([
      "Friday, December 11, the most $90",
      "Today $29",
    ]);
    expect(texts(".day-bar-name").filter(Boolean)).toEqual([
      "Nov 30",
      "Dec 7",
      "Dec 14",
      "Dec 21",
      "Today",
    ]);
  });

  it("says a day of the 30 by the range over them, to a reader too", async () => {
    await open({ ...WEEK, days: daysOf(Array.from({ length: 30 }, (_, n) => spent(n))) });
    const first = saidOfDay();
    moveTo(27);
    expect([first, saidOfDay()]).toEqual([
      ["Today: $29", "Today, the most $29"],
      ["Saturday, December 26: $27", "Saturday, December 26 $27", "Today $29"],
    ]);
  });

  it("lists every agent once asked, and the first few again", async () => {
    const { asked } = await open(WEEK, { "days=7&limit=500": { ...WEEK, agentCount: 700 } });
    await press("Show all 9");
    expect(asked().at(-1)).toBe("days=7&limit=500");
    expect(texts(".list-section > p")).toEqual(["692 more spent less."]);
    await press("Show the first 10");
    expect(asked().at(-1)).toBe("days=7&limit=10");
  });

  it("is compared in tokens where no agent has dollars", async () => {
    const total = spent(0, 3_000_000);
    const agents = [1, 2].map((n) =>
      spender(n, `LK-${n}`, spent(0, n * 1_000_000), { harness: "codex" }),
    );
    const body: Spending = {
      total,
      days: daysOf([spent(0, 2_500_000), spent(0, 500_000)]),
      projects: [spentIn("larkspur", 2, total)],
      agents: agents.toReversed(),
      agentCount: 2,
    };
    await open(body);
    expect(headings()[0]).toBe("3.0M tokens in 2 days");
    expect(texts(".day-bar-amount")).toEqual(["2.5M", "500.0K"]);
    const widths = [...document.querySelectorAll<HTMLElement>(".meter-fill")].map(
      ({ style }) => style.width,
    );
    expect(widths).toEqual(["100%", "100%", "50%"]);
  });

  it("says that nothing was spent, with nothing under it", async () => {
    const days = daysOf(Array.from({ length: 7 }, () => spent(0)));
    await open({ total: spent(0), days, projects: [], agents: [], agentCount: 0 });
    expect([headings(), texts(".spending-total p")]).toEqual([["Nothing spent in 7 days"], []]);
  });

  it("says why it can't be read, and reads it again on Retry", async () => {
    const answers: Record<string, unknown> = {
      "days=7&limit=10": Promise.reject(new Error("no answer")),
    };
    await open(WEEK, answers);
    expect(texts("[role=alert] p")).toEqual(["Couldn't read what agents spent: no answer"]);
    delete answers["days=7&limit=10"];
    await press("Retry");
    expect([texts("[role=alert]"), headings()[0]]).toEqual([[], "About $428 in 7 days"]);
  });

  it("goes back to Settings where it was opened by its address", async () => {
    await open();
    const back = document.querySelector("a.bz-way-back");
    expect([back?.textContent, back?.getAttribute("href")]).toEqual(["Settings", "/settings"]);
  });
});
