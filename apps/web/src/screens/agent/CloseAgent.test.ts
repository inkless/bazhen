// @vitest-environment happy-dom
import { act } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { CloseAgent, type CloseAgentProps, type CloseRequest } from "./CloseAgent.tsx";
import { SHELLS } from "./agent.fixture.ts";
import { clear, draw, press } from "./page.fixture.ts";

afterEach(clear);

/** What closing lark-3 with its shells is given. */
const closing = (over: Pick<CloseAgentProps, "onClose">): CloseAgentProps => ({
  agent: { name: "lark-3", state: "running" },
  shells: SHELLS,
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

describe("CloseAgent", () => {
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

  it("keeps a ticked shell, and doesn't confirm ending what runs in it", () => {
    const closed: CloseRequest[] = [];
    draw(CloseAgent, closing({ onClose: (request) => closed.push(request) }));
    press("Close…");
    act(() => document.querySelector<HTMLElement>(".agent-close-shells input")?.click());
    press("Close agent");
    expect(closed).toEqual([{ keepShells: ["term_dev"], confirmedBusy: [] }]);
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
