// @vitest-environment happy-dom
import type { AgentToldResponse } from "@bazhen/protocol/web";
import { act, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import type { SizeClass } from "../../shell/Shell.tsx";
import { LEAD, presetDefinition, presetsAnswer } from "../../subjects/presets.fixture.ts";
import { START_TEXTS } from "../../subjects/start-texts.fixture.ts";
import { agentBody, wireCard, wireId } from "../agent/agent.fixture.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { settle } from "../tasks/forms.fixture.ts";
import { AgentText } from "./AgentText.tsx";
import { TOLD } from "./agent-text.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(unmount);

const ID = wireId("agent", 1);
const PRESETS = presetsAnswer([
  LEAD,
  presetDefinition("release-writer", { title: "Release writer", source: "user" }),
]);

/** The page of agent 1, named ada, started as `preset` and told `told`. */
async function open(
  told: AgentToldResponse | (() => unknown),
  preset: string | null = "release-writer",
  size: SizeClass = "large",
  texts = START_TEXTS,
) {
  const answers: Record<string, () => unknown> = {
    [`/v1/agents/${ID}/told`]: typeof told === "function" ? told : () => told,
    "/v1/presets/texts": () => texts,
  };
  const page = mount((path) => answers[path]?.() ?? PRESETS, null);
  page.render(createElement(AgentText, { id: ID, size }));
  const labels: Record<string, string> = preset === null ? {} : { role: preset };
  act(() => page.fake.view(1, agentBody({ card: wireCard({ name: "ada", labels }) })));
  await settle();
  return page;
}

const words = (selector: string) =>
  [...document.querySelectorAll(selector)].map((e) => e.textContent);
const folds = () =>
  [...document.querySelectorAll("details")].map((fold) => [
    fold.querySelector("summary")?.textContent,
    fold.open,
  ]);
const toToday = async () => {
  const tab = [...document.querySelectorAll<HTMLElement>("[role=tab]")].at(-1);
  act(() => tab?.click());
  await settle();
};

describe("the text an agent got", () => {
  it("is shown in its parts, with a note where today's is another, beside the list", async () => {
    await open(TOLD.changed);
    expect(folds()).toEqual([
      ["Bazhen's text How to work with Bazhen", false],
      ["Release writer Your own preset", true],
      ["Its own folder As the preset names one", true],
      ["All agents What you tell them, in AGENTS.md", true],
      ["Its worktree Where it works, and on which branch", false],
    ]);
    expect([words("[role=tab]"), words(".starts-note"), words("[aria-current]")]).toEqual([
      ["As @ada got it", "As it is today"],
      ["Today's text is different. This agent goes on with the one below, also after a restart."],
      ["Release writer"],
    ]);
  });

  it("has no note where today's is the same, or can't be told from it", async () => {
    const notes = [];
    for (const told of [TOLD.same, TOLD.whole]) {
      await open(told);
      notes.push([words(".starts-note"), folds().length]);
      unmount();
    }
    expect(notes).toEqual([
      [[], 2],
      [[], 0],
    ]);
  });

  it("has today's a press away: the preset's page, or the shared text for no preset", async () => {
    await open(TOLD.same);
    await toToday();
    const ofPreset = folds().map(([title]) => title);
    unmount();
    await open(TOLD.noPreset, null);
    const plain = folds();
    await toToday();
    expect(plain).toEqual([["Bazhen's text How to work with Bazhen", true]]);
    expect([
      ofPreset[1],
      ofPreset.length,
      words("h2.starts-title"),
      words("mark").length > 0,
    ]).toEqual(["Release writer Your own preset", 4, ["Standard"], true]);
  });

  it("has the person's own words for all below the shared text of today, for no preset", async () => {
    const own = "Never push to a main branch.";
    await open(TOLD.noPreset, null, "large", { ...START_TEXTS, own });
    await toToday();
    expect(words("[role=tabpanel] .starts-opening .starts-told")).toEqual([own]);
  });

  it("is named by what an agent without a preset was told: Minimal for nothing", async () => {
    const names = [];
    for (const told of [TOLD.noPreset, TOLD.unkept, TOLD.nothing, TOLD.minimal]) {
      await open(told, null);
      names.push(words("h2.starts-title"));
      unmount();
    }
    expect(names).toEqual([["Standard"], ["Standard"], ["Minimal"], ["Minimal"]]);
  });

  it("has a Minimal agent's few words and the person's own, and today's of both a press away", async () => {
    const own = "Never push on a Friday.";
    await open(TOLD.minimal, null, "large", { ...START_TEXTS, minimal: "Other words.", own });
    const got = folds();
    await toToday();
    expect([got, words("[role=tabpanel] .starts-told")]).toEqual([
      [
        ["Minimal A few words about Bazhen, nothing more.", true],
        ["All agents What you tell them, in AGENTS.md", true],
      ],
      ["Other words.", own],
    ]);
  });

  it("says so plainly where today's can't be shown or compared", async () => {
    await open(TOLD.gone, "scribe");
    const gone = [words(".starts-note b"), folds()[1]?.[0]];
    await toToday();
    const today = words("[role=tabpanel]");
    unmount();
    await open(TOLD.same, "leader");
    await toToday();
    const renamed = words("[role=tabpanel]");
    unmount();
    await open(TOLD.noFolder);
    expect([gone, today, renamed, words(".starts-note b")]).toEqual([
      [["Its preset is no longer there."], "Scribe Its preset's words"],
      ["Its preset is no longer there, so it has no text today."],
      ["Its preset has another name now. Pick it in the list to see its text."],
      ["Its project's folder is no longer there,"],
    ]);
  });

  it("tells an agent told nothing from one told only of its worktree, and from one not kept", async () => {
    const seen = [];
    for (const told of [TOLD.nothing, TOLD.worktreeOnly, TOLD.unkept]) {
      await open(told, null);
      seen.push([
        words(".starts-text > p, [role=tabpanel] > p"),
        folds().length,
        words("[role=tab]").length,
      ]);
      unmount();
    }
    expect(seen).toEqual([
      [["Bazhen told it nothing."], 0, 0],
      [["Bazhen told it nothing but this."], 1, 0],
      [[expect.stringContaining("wasn't kept")], 0, 2],
    ]);
  });

  it("leads back to its agent, also in a compact window, where it stands alone", async () => {
    await open(TOLD.same, "release-writer", "compact");
    const back = document.querySelector(".bz-page-head a");
    expect([back?.textContent, back?.getAttribute("href"), words("h1"), words("nav")]).toEqual([
      "agent @ada",
      `/agents/${ID}`,
      ["Release writer"],
      [],
    ]);
  });

  it("says why it can't be read, and reads it again when asked", async () => {
    const problem = { code: "x", message: "It broke." };
    let answer = (): unknown => Promise.reject(Object.assign(new Error("no"), { problem }));
    await open(() => answer());
    const said = words("[role=alert]")[0];
    answer = () => TOLD.same;
    const retry = [...document.querySelectorAll<HTMLElement>("[role=alert] button")][0];
    act(() => retry?.click());
    await settle();
    expect([said?.includes("It broke."), words("[role=alert]"), folds().length]).toEqual([
      true,
      [],
      2,
    ]);
  });
});
