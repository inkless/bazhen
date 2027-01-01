// @vitest-environment happy-dom
import type { StartTextsResponse } from "@bazhen/protocol/web";
import { act, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import type { SizeClass } from "../../shell/Shell.tsx";
import { StartFormContext } from "../../shell/start-form.ts";
import { LEAD, presetDefinition, presetsAnswer } from "../../subjects/presets.fixture.ts";
import { START_TEXTS } from "../../subjects/start-texts.fixture.ts";
import { RELEASE_NOTE, RELEASE_NOTE_WHOLE, skillsAnswer } from "../../subjects/skills.fixture.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { PresetsScreen, type TodaysPage } from "./PresetsScreen.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(unmount);

const OWN = presetDefinition("release-writer", { title: "Release writer", source: "user" });
const PRESETS = presetsAnswer([LEAD, OWN]);

interface Shown {
  readonly show?: TodaysPage;
  readonly size?: SizeClass;
  readonly texts?: () => unknown;
  readonly presets?: unknown;
  readonly toForm?: () => void;
  /** What the reads of skills answer. */
  readonly skills?: Record<string, () => unknown>;
}

/** Lets what was asked be answered, and drawn. */
const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 0)));

/** The page of `show`, once the daemon answered. */
async function open(shown: Shown = {}) {
  const {
    show,
    size = "large",
    texts = () => START_TEXTS,
    presets = PRESETS,
    toForm,
    skills,
  } = shown;
  const answers: Record<string, () => unknown> = { "/v1/presets/texts": texts, ...skills };
  const page = mount((path) => answers[path]?.() ?? presets, null);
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
/** Where the file `name` is in the config folder. */
const at = (name: string) => `/home/ada/.config/bazhen/${name}`;
const preset = (key: string): TodaysPage => ({ of: "preset", key });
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
      ["Bazhen's text How to work with Bazhen the project's folder", false],
      ["Release writer Your own preset", true],
      ["Its own folder As the preset names one the project's folder and the agent's name", true],
      ["Its worktree Only for an agent given one the folder and the branch", false],
    ]);
  });

  it("says a preset that comes with Bazhen does", async () => {
    await open({ show: preset("lead") });
    expect(folds()[1]).toEqual(["Lead From Bazhen", true]);
  });

  it("names the file that changes each text, and whose it is", async () => {
    const files = ["AGENTS.md", "reminders/shortened.md"];
    const pages: TodaysPage[] = [
      preset("lead"),
      preset("release-writer"),
      { of: "text" },
      { of: "minimal" },
      { of: "own" },
      { of: "reminders" },
    ];
    const said = [];
    for (const show of pages) {
      await open({
        show,
        presets: presetsAnswer([LEAD, OWN], { files }),
        texts: () => ({ ...START_TEXTS, own: "Never push to a main branch." }),
      });
      said.push(words(".starts-file"));
      unmount();
    }
    const shipped = (name: string) =>
      `This text is Bazhen's. A file of yours, ${at(name)}, takes its place.`;
    expect(said).toEqual([
      [`${shipped("presets/lead.md")} How to write one`],
      [`Your file: ${at("presets/release-writer.md")}. How to write one`],
      [
        `${shipped("prompts/bazhen.md")} What you write in AGENTS.md is added after it. How to write one`,
      ],
      [
        `${shipped("prompts/minimal.md")} What you write in AGENTS.md is added after it. How to write one`,
      ],
      [`Your file: ${at("AGENTS.md")}. More in the docs`],
      [shipped("reminders/nearly-full.md"), `Your file: ${at("reminders/shortened.md")}.`],
    ]);
  });

  it("says nothing of whose a text is, or that there is none, while the presets can't be read", async () => {
    const said = [];
    for (const of of ["text", "own", "reminders"] as const) {
      await open({ show: { of }, presets: refused() });
      said.push(words(".starts-file"));
      unmount();
    }
    expect(said).toEqual([
      ["What you write in AGENTS.md is added after it. How to write one"],
      ["More in the docs"],
      [],
    ]);
  });

  it("shows a person's own words for all, says where to write them, or why they can't be used", async () => {
    const own = "Never push to a main branch.";
    await open({
      show: { of: "own" },
      presets: presetsAnswer([LEAD], { files: ["AGENTS.md"] }),
      texts: () => ({ ...START_TEXTS, own }),
    });
    const shown = words(".starts-told");
    unmount();
    await open({ show: { of: "own" } });
    const none = [words(".starts-file"), words(".starts-told")];
    unmount();
    const problems = [{ file: "AGENTS.md", problem: "it isn't a regular file" }];
    await open({ show: { of: "own" }, presets: presetsAnswer([LEAD], { problems }) });
    expect([shown, none, words(".starts-file")]).toEqual([
      [own],
      [
        [
          "Nothing yet. Write it in /home/ada/.config/bazhen/AGENTS.md, or ask an agent to. More in the docs",
        ],
        [],
      ],
      [
        "Your file: /home/ada/.config/bazhen/AGENTS.md. Bazhen can't use it: it isn't a regular file. It says nothing. More in the docs",
      ],
    ]);
  });

  it("shows the few words a Minimal agent starts with, or that the person's file says nothing", async () => {
    await open({ show: { of: "minimal" } });
    const shipped = [words("h2.starts-title"), words(".starts-told")];
    unmount();
    await open({
      show: { of: "minimal" },
      presets: presetsAnswer([LEAD], { files: ["prompts/minimal.md"] }),
      texts: () => ({ ...START_TEXTS, minimal: "" }),
    });
    expect([shipped, words(".starts-file"), words(".starts-told")]).toEqual([
      [
        ["Minimal"],
        ["You run in Bazhen, beside other agents. bazhen --help says how to reach them."],
      ],
      [
        `Your file: ${at("prompts/minimal.md")}. It says nothing. What you write in AGENTS.md is added after it. How to write one`,
      ],
      [],
    ]);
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
        "PresetsLeadRelease writerStandardMinimal",
        "SharedAll agentsReminders",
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
      [["Standard"], ["What agents start with"], 0],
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
    await open({
      show: { of: "reminders" },
      texts,
      presets: presetsAnswer([LEAD], {
        files: ["reminders/nearly-full.md", "reminders/shortened.md"],
      }),
    });
    expect([sent, words(".starts-part")]).toEqual([
      [
        "Nearly fullThis text is Bazhen's. A file of yours, /home/ada/.config/bazhen/reminders/nearly-full.md, takes its place.Your memory is nearly full. Write down where you are.",
        "Once it was shortenedThis text is Bazhen's. A file of yours, /home/ada/.config/bazhen/reminders/shortened.md, takes its place.Your memory was shortened. Read your notes first.",
      ],
      [
        "Nearly fullYour file: /home/ada/.config/bazhen/reminders/nearly-full.md.Off: your file for it is blank.",
        "Once it was shortenedYour file: /home/ada/.config/bazhen/reminders/shortened.md.Not sent, as your file can't be used: it is too long.",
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
      ["Couldn't read what agents start with: It broke."],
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

  it("show a skill in the list and as an agent reads it, with its file, but not what heads that", async () => {
    await open({
      show: { of: "skill", name: "release-note" },
      skills: {
        "/v1/skills": () => skillsAnswer({ skills: [RELEASE_NOTE] }),
        "/v1/skills/release-note": () => RELEASE_NOTE_WHOLE,
      },
    });
    expect([
      words(".starts-list [aria-current]"),
      words(".starts-says"),
      words(".starts-file code"),
      words(".starts-told li").map((item) => item?.trim()),
    ]).toEqual([
      ["release-note"],
      [RELEASE_NOTE.description],
      [at("skills/release-note/SKILL.md")],
      [
        "Leave out what only the code's authors would see.",
        "Begin from the template in template.md.",
      ],
    ]);
    expect(words(".starts-told")[0]).toMatch(/^Read what changed/);
  });

  it("say why a skill can't be read, and offer to try again", async () => {
    await open({
      show: { of: "skill", name: "ask" },
      skills: { "/v1/skills/ask": refused },
    });
    expect(document.body.textContent).toContain("Couldn't read this text: It broke.");
    expect(words(".starts-text button")).toEqual(["Retry"]);
  });
});
