// @vitest-environment happy-dom
import { act } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { CloseAgent, type CloseAgentProps, type CloseRequest } from "./CloseAgent.tsx";
import { SHELLS } from "./agent.fixture.ts";
import { clear, draw, press } from "./page.fixture.ts";

afterEach(clear);

/** What closing lark-3 with its shells is given. */
const closing = (over: Pick<CloseAgentProps, "onClose">): CloseAgentProps => ({
  agent: { label: "@lark-3", state: "running" },
  shells: SHELLS,
  unlisted: 0,
  found: [],
  isRemote: false,
  isDisabled: false,
  ...over,
});

/** The shells once a program has started in the one at its prompt. */
const REBASING = SHELLS.map((shell) =>
  shell.id === "term_git" ? { ...shell, program: "git rebase" } : shell,
);

/** The shells once the dev server's has been lost. */
const LOST = SHELLS.map((shell) =>
  shell.id === "term_dev" ? { ...shell, state: "lost" as const, program: null } : shell,
);

/** What the dialog says of shells it doesn't list. */
const said = () =>
  [...document.querySelectorAll("[role=alertdialog] p, [role=dialog] p")]
    .filter((p) => p.textContent?.includes("more of its shells"))
    .map((p) => p.textContent);

describe("CloseAgent", () => {
  it("says how many more shells close with it than it lists", () => {
    const { again } = draw(CloseAgent, closing({ onClose: () => undefined }));
    press("Close…");
    const seen = [said()];
    again({ ...closing({ onClose: () => undefined }), unlisted: 4 });
    seen.push(said());
    expect(seen).toEqual([[], ["4 more of its shells close too."]]);
  });

  it("says of one on another computer that what it is doing there goes on", () => {
    draw(CloseAgent, { ...closing({ onClose: () => undefined }), isRemote: true });
    press("Close…");
    const words = document.querySelector("[role=alertdialog] p, [role=dialog] p")?.textContent;
    expect(words).toContain("what it is doing there goes on");
  });

  it("confirms ending only the programs it showed as it opened", () => {
    const closed: CloseRequest[] = [];
    const props = closing({ onClose: (request) => closed.push(request) });
    const { again } = draw(CloseAgent, props);
    press("Close…");
    again({ ...props, shells: REBASING });
    press("Close agent");
    expect(closed).toEqual([
      { keepShells: [], confirmedBusy: [{ terminalId: "term_dev", program: "pnpm dev" }] },
    ]);
  });

  it("names what a refused close found, in shells it lists and in others, and confirms it", () => {
    const closed: CloseRequest[] = [];
    const found = [
      { terminalId: "term_git", program: "vim" },
      { terminalId: "term_far", program: "cargo test" },
    ];
    draw(CloseAgent, { ...closing({ onClose: (request) => closed.push(request) }), found });
    press("Close…");
    const words = document.querySelector("[role=alertdialog]")?.textContent;
    press("Close agent");
    expect([
      words?.includes("Keep git (vim is running)"),
      words?.includes("ending with them: cargo test."),
      closed[0]?.confirmedBusy,
    ]).toEqual([true, true, [{ terminalId: "term_dev", program: "pnpm dev" }, ...found]]);
  });

  it("keeps a ticked shell, and doesn't confirm ending what runs in it", () => {
    const closed: CloseRequest[] = [];
    draw(CloseAgent, closing({ onClose: (request) => closed.push(request) }));
    press("Close…");
    act(() => document.querySelector<HTMLElement>(".agent-close-shells input")?.click());
    press("Close agent");
    expect(closed).toEqual([{ keepShells: ["term_dev"], confirmedBusy: [] }]);
  });

  it("forgets a shell ticked in a dialog that was cancelled", () => {
    const closed: CloseRequest[] = [];
    draw(CloseAgent, closing({ onClose: (request) => closed.push(request) }));
    press("Close…");
    act(() => document.querySelector<HTMLElement>(".agent-close-shells input")?.click());
    press("Cancel");
    press("Close…");
    press("Close agent");
    expect(closed.map(({ keepShells }) => keepShells)).toEqual([[]]);
  });

  it("doesn't ask to keep a ticked shell that has ended since", () => {
    const closed: CloseRequest[] = [];
    const props = closing({ onClose: (request) => closed.push(request) });
    const { again } = draw(CloseAgent, props);
    press("Close…");
    act(() => document.querySelector<HTMLElement>(".agent-close-shells input")?.click());
    again({ ...props, shells: LOST });
    press("Close agent");
    expect(closed).toEqual([{ keepShells: [], confirmedBusy: [] }]);
  });
});
