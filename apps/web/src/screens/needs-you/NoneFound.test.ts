// @vitest-environment happy-dom
import type { NoneFound as Found } from "@bazhen/protocol/web";
import { act, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { NoneFound } from "./NoneFound.tsx";
import { mounted } from "./needs.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(unmount);

const INSTALL =
  "Bazhen finds no agent program on the computer it runs on. Install Claude Code, Codex or opencode there, then look again.";
const STILL_NONE =
  "Still none found. Does claude, codex or opencode start in a new terminal there?";

const LOOKED = {
  shell: "/bin/zsh",
  capturedAt: "t",
  kept: 1,
  removed: {},
  refused: [],
  unchanged: [],
};

/**
 * The line for `found`, of a Bazhen that answers Look again with `looks`. `happened` is what it
 * asked of the daemon, and "read" each time it had what was found read anew.
 */
function line(found: Found = {}, looks: () => unknown = () => LOOKED) {
  const happened: string[] = [];
  const { element, render } = mount((path) => {
    happened.push(path);
    return looks();
  });
  const untilReadAgain = async () => void happened.push("read");
  render(createElement(NoneFound, { found, untilReadAgain }));
  const button = () => element.querySelector("button");
  const press = () => act(async () => button()?.click());
  const notes = () => [...element.querySelectorAll("p")].map((p) => p.textContent);
  return { element, happened, button, press, notes };
}

describe("the line where Bazhen finds no agent program", () => {
  it("says so, with each maker's own page on installing, and a button to look again", () => {
    const { element, notes, button } = line();
    const links = [...element.querySelectorAll("a")];
    expect([
      notes(),
      button()?.textContent,
      links.map((a) => [a.textContent, a.href, a.target, a.rel]),
    ]).toEqual([
      [INSTALL],
      "Look again",
      [
        ["Claude Code", "https://code.claude.com/docs/en/setup"],
        ["Codex", "https://developers.openai.com/codex/cli"],
        ["opencode", "https://opencode.ai/docs/"],
      ].map((link) => [...link, "_blank", "noopener noreferrer"]),
    ]);
  });

  it("says there may be one where the login shell didn't say where to look", () => {
    const unanswered = { shell: "/bin/zsh", why: "it didn't answer within 10 s" };
    expect(line({ unanswered }).notes()).toEqual([
      "Bazhen finds no agent program, but there may be one: your login shell, /bin/zsh, didn't say where to look (it didn't answer within 10 s). Look again, or install Claude Code, Codex or opencode.",
    ]);
  });

  it("says it is looking, asks once however often it is pressed, then that none was found", async () => {
    const looked = Promise.withResolvers<unknown>();
    const { notes, press, happened, button } = line({}, () => looked.promise);
    await press();
    await press();
    const during = [button()?.textContent, [...happened], notes()];
    await act(async () => looked.resolve(LOOKED));
    expect([during, [button()?.textContent, happened, notes()]]).toEqual([
      ["Looking…", ["/v1/daemon/env/ask"], [INSTALL]],
      ["Look again", ["/v1/daemon/env/ask", "read"], [INSTALL, STILL_NONE]],
    ]);
  });

  it("gives the daemon's reason where the login shell gives no answer", async () => {
    const message =
      "your login shell, /bin/zsh, didn't say where to look: it didn't answer within 10 s. Nothing changed";
    const { notes, press } = line({}, () =>
      Promise.reject(Object.assign(new Error("x"), { problem: { code: "unavailable", message } })),
    );
    await press();
    expect(notes()).toEqual([INSTALL, `Y${message.slice(1)}.`]);
  });
});
