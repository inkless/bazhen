// @vitest-environment happy-dom
import { act, createElement, useState } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { RestartAgent } from "./RestartAgent.tsx";
import { clear, draw, press } from "./page.fixture.ts";

afterEach(clear);

const ACTIVITIES = [
  "idle",
  "done",
  "failed",
  "limited",
  "working",
  "needs_approval",
  "waiting_input",
  "unknown",
  null,
] as const;

const BACK = "and it comes back on its conversation.";
const AT_WORK = "It is at work. What it is doing stops,";
const MAY_BE = `Bazhen can't tell whether it is at work. What it may be doing stops, ${BACK}`;

/** The button while `other` than its own command is on its way, or once pressed its own. */
function Sending({ other }: { other: boolean }) {
  const [isSent, setSent] = useState(false);
  return createElement(RestartAgent, {
    label: "@lark-3",
    activity: "idle",
    isRemote: false,
    launcher: null,
    isDisabled: [isSent, other].includes(true),
    isRefused: false,
    onRestart: () => setSent(true),
    onAnswered: () => undefined,
  });
}

describe("RestartAgent", () => {
  it("restarts an idle agent at once, and one at work or that may be only once confirmed", () => {
    const said = ACTIVITIES.map((activity) => {
      const asked: boolean[] = [];
      draw(RestartAgent, {
        label: "@lark-3",
        activity,
        isRemote: false,
        launcher: null,
        isDisabled: false,
        isRefused: false,
        onRestart: (confirmed) => asked.push(confirmed),
        onAnswered: () => undefined,
      });
      press("Restart");
      const pressed = [...asked];
      const words = document.querySelector("[role=alertdialog] .dialog-body")?.textContent;
      act(() => document.querySelector<HTMLElement>(".dialog-actions .button-danger")?.click());
      clear();
      return [activity, pressed, asked, words];
    });
    expect(said).toEqual([
      ["idle", [false], [false], undefined],
      ["done", [false], [false], undefined],
      ["failed", [false], [false], undefined],
      ["limited", [false], [false], undefined],
      ["working", [], [true], `${AT_WORK} ${BACK}`],
      ["needs_approval", [], [true], `${AT_WORK} the permission it asks for goes with it, ${BACK}`],
      ["waiting_input", [], [true], `${AT_WORK} the question it asks goes with it, ${BACK}`],
      ["unknown", [], [true], MAY_BE],
      [null, [], [true], MAY_BE],
    ]);
  });

  it("restarts one on another computer at once, as what it is doing there goes on", () => {
    const asked: boolean[] = [];
    for (const activity of ["working", "unknown"] as const) {
      draw(RestartAgent, {
        label: "@lark-3",
        activity,
        isRemote: true,
        launcher: null,
        isDisabled: false,
        isRefused: false,
        onRestart: (confirmed) => asked.push(confirmed),
        onAnswered: () => undefined,
      });
      press("Restart");
      clear();
    }
    expect(asked).toEqual([false, false]);
  });

  it("asks once a restart is refused, by what the agent says by then, and tells either answer", () => {
    const answered = (["idle", "working"] as const).map((activity) =>
      ["Restart", "Cancel"].map((answer) => {
        const restarted: boolean[] = [];
        let told = 0;
        draw(RestartAgent, {
          label: "@lark-3",
          activity,
          isRemote: false,
          launcher: null,
          isDisabled: false,
          isRefused: true,
          onRestart: (confirmed) => restarted.push(confirmed),
          onAnswered: () => {
            told += 1;
          },
        });
        const words = document.querySelector("[role=alertdialog] .dialog-body")?.textContent;
        act(() =>
          [...document.querySelectorAll<HTMLElement>(".dialog-actions button")]
            .find((button) => button.textContent === answer)
            ?.click(),
        );
        clear();
        return [words, restarted, told];
      }),
    );
    const at = `${AT_WORK} ${BACK}`;
    expect(answered).toEqual([
      [
        [MAY_BE, [true], 1],
        [MAY_BE, [], 1],
      ],
      [
        [at, [true], 1],
        [at, [], 1],
      ],
    ]);
  });

  it("is busy, not disabled, while its own restart is on its way, so it keeps the focus", () => {
    const states = [false, true].map((other) => {
      const { box } = draw(Sending, { other });
      press("Restart");
      const button = box.querySelector("button");
      const state = [button?.disabled, button?.hasAttribute("data-pending")];
      clear();
      return state;
    });
    expect(states).toEqual([
      [false, true],
      [true, false],
    ]);
  });
});
