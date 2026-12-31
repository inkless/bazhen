// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { listedSkill, RELEASE_NOTE, skillsAnswer } from "../../subjects/skills.fixture.ts";
import { useSkills } from "../../subjects/skills.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { SkillList } from "./SkillList.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(unmount);

const never = () => () => undefined;

/** The part, over the skills as the page reads them. */
const Read = () => createElement(SkillList, { read: useSkills(never).read });

async function open(answer: () => unknown) {
  mount(answer, null).render(createElement(Read));
  await act(() => new Promise((resolve) => setTimeout(resolve, 0)));
}
const words = (selector: string) =>
  [...document.querySelectorAll(selector)].map((e) => e.textContent);

describe("the skills in Settings", () => {
  it("each lead to what they say", async () => {
    await open(() => skillsAnswer({ skills: [listedSkill("ask"), RELEASE_NOTE] }));
    const ways = [...document.querySelectorAll("li a")];
    expect([
      words("li .preset-list-words"),
      ways.map((way) => [way.getAttribute("aria-label"), way.getAttribute("href")]),
      words(".settings-problem"),
    ]).toEqual([
      [
        "askUse for a ask.",
        "release-noteWrite a release note. Use when a version is about to go out.",
      ],
      [
        ["Read ask", "/presets/skills/ask"],
        ["Read release-note", "/presets/skills/release-note"],
      ],
      [],
    ]);
  });

  it("say where one would be while there is none", async () => {
    await open(() => skillsAnswer());
    expect([words("li"), words("p:last-child")]).toEqual([
      [],
      [
        "None yet. Each is a folder in /home/ada/.config/bazhen/skills. Write one there, or ask an agent to.",
      ],
    ]);
  });

  it("say what is left out and which agents get none, and why", async () => {
    await open(() =>
      skillsAnswer({
        problems: [{ file: "skills/ask/SKILL.md", problem: "the folder has no such file" }],
        refused: [
          { harness: "claude-code", launcher: null, why: "it is off" },
          { harness: "codex", launcher: "gateway", why: "it is old" },
        ],
      }),
    );
    expect(words(".settings-problem")).toEqual([
      "Left out: skills/ask/SKILL.md, the folder has no such file.",
      "Agents of Claude Code don't get them: it is off.",
      "Agents of Codex through gateway don't get them: it is old.",
    ]);
  });

  it("say why they can't be read", async () => {
    const problem = { code: "x", message: "It broke." };
    await open(() => Promise.reject(Object.assign(new Error("no"), { problem })));
    expect(words("[role=alert]")).toEqual(["Couldn't read the skills: It broke."]);
  });
});
