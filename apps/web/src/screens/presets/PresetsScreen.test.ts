// @vitest-environment happy-dom
import type { StartTextsResponse } from "@bazhen/protocol/web";
import { act, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import type { StartsPage } from "../../shell/routes.ts";
import type { SizeClass } from "../../shell/Shell.tsx";
import { StartFormContext } from "../../shell/start-form.ts";
import { LEAD, presetDefinition, presetsAnswer } from "../../subjects/presets.fixture.ts";
import { START_TEXTS } from "../../subjects/start-texts.fixture.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { PresetsScreen } from "./PresetsScreen.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(unmount);

const OWN = presetDefinition("release-writer", { title: "Release writer", source: "user" });
const PRESETS = presetsAnswer([LEAD, OWN]);

interface Shown {
  readonly show?: StartsPage;
  readonly size?: SizeClass;
  readonly texts?: () => unknown;
  readonly toForm?: () => void;
}

/** Lets what was asked be answered, and drawn. */
const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 0)));

/** The page of `show`, once the daemon answered. */
async function open({ show, size = "large", texts = () => START_TEXTS, toForm }: Shown = {}) {
  const answers: Record<string, () => unknown> = { "/v1/presets/texts": texts };
  const page = mount((path) => answers[path]?.() ?? PRESETS, null);
  const screen = createElement(PresetsScreen, { show, size });
  page.render(createElement(StartFormContext, { value: toForm ?? null }, screen));
  await settle();
  return page;
}

const words = (selector: string) =>
  [...document.querySelectorAll(selector)].map((e) => e.textContent);
/** Each fold: what heads it, and whether it is open. */
const folds = () =>
  [...document.querySelectorAll("details")].map((fold) => [
    fold.querySelector("summary")?.textContent,
    fold.open,
  ]);
const preset = (key: string): StartsPage => ({ of: "preset", key });
const withReminders = (reminders: StartTextsResponse["reminders"]) => () => ({
  ...START_TEXTS,
  reminders,
});

const refused = () =>
  Promise.reject(Object.assign(new Error("no"), { problem: { code: "x", message: "It broke." } }));

describe("what agents start with", () => {
  it("shows a person's own preset in its parts, saying whose each is and what is filled in", async () => {
    await open({ show: preset("release-writer") });
    expect(folds()).toEqual([
      ["Shared by every preset How to work with Bazhen the project's folder", false],
      ["Release writer Your own preset", true],
      ["Its own folder As the preset names one the project's folder and the agent's name", true],
      ["Its worktree Only for an agent given one the folder and the branch", false],
    ]);
  });

  it("says a preset that comes with Bazhen does", async () => {
    await open({ show: preset("lead") });
    expect(folds()[1]).toEqual(["Lead From Bazhen", true]);
  });

  it("draws a text as the Markdown it is, with each part filled in marked where it goes", async () => {
    await open({ show: preset("release-writer") });
    const folder = ".starts-fold:nth-child(3) .starts-fold-body";
    expect([
      words(folder),
      words(`${folder} mark`),
      words(".starts-fold-body h4"),
      words(".starts-fold-body code"),
    ]).toEqual([
      ["Your own folder: the project's folder/releases/the agent's name"],
      ["the project's folder", "the agent's name"],
      ["Words to the person"],
      ["bazhen inbox escalate"],
    ]);
  });

  it("shows a text too long to draw as it is written, with its marks", async () => {
    const long = `# Not a heading\n${"word ".repeat(400_000)}`;
    const shared: StartTextsResponse["shared"] = [
      { kind: "words", text: `\n\n${long}` },
      { kind: "filled", with: "branch" },
    ];
    await open({ show: { of: "text" }, texts: () => ({ ...START_TEXTS, shared }) });
    expect([words("pre")[0] === `${long}the branch`, words("pre mark")]).toEqual([
      true,
      ["the branch"],
    ]);
  });

  it("lists every page, on the first preset until one is picked, where there is room", async () => {
    await open();
    expect([words("nav section"), words("nav [aria-current]"), words("h2.starts-title")]).toEqual([
      [
        "PresetsLeadRelease writer",
        "For every presetShared textReminders",
        "Bazhen's toolsFor Claude CodeFor Codex",
      ],
      ["Lead"],
      ["Lead"],
    ]);
  });

  it("lists the tools of the harnesses Bazhen starts agents on, and no other", async () => {
    await open({ texts: () => ({ ...START_TEXTS, tools: START_TEXTS.tools.slice(0, 1) }) });
    const one = words("nav section:nth-child(3)");
    unmount();
    await open({ texts: () => ({ ...START_TEXTS, tools: [] }) });
    expect([one, words("nav section:nth-child(3)")]).toEqual([
      ["Bazhen's toolsFor Claude Code"],
      [],
    ]);
  });

  it("shows the list or a page by itself in a compact window, each with its way back", async () => {
    await open({ size: "compact" });
    const list = [words("h1"), words("header a"), document.querySelectorAll("nav").length];
    unmount();
    await open({ size: "compact", show: { of: "text" } });
    expect([
      list,
      [words("h1"), words("header a"), document.querySelectorAll("nav").length],
    ]).toEqual([
      [["What agents start with"], ["Settings"], 1],
      [["Shared text"], ["What agents start with"], 0],
    ]);
  });

  it("goes back to the start form where the person came from it", async () => {
    let times = 0;
    await open({ toForm: () => (times += 1) });
    const back = document.querySelector<HTMLElement>("header button");
    act(() => back?.click());
    expect([back?.textContent, words("header a"), times]).toEqual(["Start an agent", [], 1]);
  });

  it("shows the reminders sent, and why one isn't", async () => {
    const texts = withReminders({
      nearlyFull: { kind: "off" },
      shortened: { kind: "unusable", why: "it is too long" },
    });
    await open({ show: { of: "reminders" } });
    const sent = words(".starts-part");
    unmount();
    await open({ show: { of: "reminders" }, texts });
    expect([sent, words(".starts-part")]).toEqual([
      [
        "Nearly fullYour memory is nearly full. Write down where you are.",
        "Once it was shortenedYour memory was shortened. Read your notes first.",
      ],
      [
        "Nearly fullOff: your file for it is blank.",
        "Once it was shortenedNot sent, as your file can't be used: it is too long.",
      ],
    ]);
  });

  it("shows each harness's own commands, those left where it only reads, and what it is told first", async () => {
    await open({ show: { of: "tools", harness: "claude-code" } });
    const claude = [words(".starts-verbs li"), words(".starts-opening")];
    unmount();
    await open({ show: { of: "tools", harness: "codex" } });
    expect([claude, [words(".starts-verbs li"), words(".starts-opening")]]).toEqual([
      [
        [
          "Agentslist, send",
          "Tasksevery command",
          "Questions to youask one, take one back",
          "Terminalsread a screen",
        ],
        [],
      ],
      [
        [
          "Taskslist, startIn a mode that only reads: list",
          "Questions to youask oneIn a mode that only reads: none",
        ],
        ["What Codex is told before the textBazhen's tools are how you reach the other agents."],
      ],
    ]);
  });

  it("says so where there is no such preset or tool", async () => {
    await open({ show: preset("gone") });
    const gone = words(".starts-text p");
    unmount();
    await open({ show: { of: "tools", harness: "other" } });
    expect([gone, words(".starts-text p")]).toEqual([
      ["There is no preset of this name."],
      ["Bazhen runs no agents there."],
    ]);
  });

  it("says why it can't be read, and reads it when asked again", async () => {
    const answers = [refused, () => START_TEXTS];
    await open({ show: { of: "text" }, texts: () => answers.shift()?.() });
    const failed = words("[role=alert] p");
    act(() => document.querySelector<HTMLElement>("[role=alert] button")?.click());
    await settle();
    expect([failed, words("[role=alert]"), words(".starts-part mark")]).toEqual([
      ["Couldn't read what agents start with. It broke."],
      [],
      ["the project's folder"],
    ]);
  });

  it("reads it again as the page comes back in sight, and keeps what it has where that fails", async () => {
    const other: StartTextsResponse = { ...START_TEXTS, shared: [{ kind: "words", text: "New." }] };
    const answers = [() => START_TEXTS, () => other, refused];
    const { host } = await open({ show: { of: "text" }, texts: () => answers.shift()?.() });
    act(() => host.show());
    await settle();
    const again = words(".starts-part");
    act(() => host.show());
    await settle();
    expect([again, words(".starts-part"), answers.length]).toEqual([["New."], ["New."], 0]);
  });
});
