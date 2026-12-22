// @vitest-environment happy-dom
import { act } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { AgentActions } from "./AgentActions.tsx";
import { agentDetails } from "./agent.fixture.ts";
import { buttons, clear, draw, press } from "./page.fixture.ts";

afterEach(clear);

/** Presses the button of the open dialog labelled `label`, and not the one that opened it. */
const answer = (label: string) =>
  act(() =>
    [...document.querySelectorAll<HTMLElement>("[role=alertdialog] button")]
      .find((button) => button.textContent === label)
      ?.click(),
  );
const forceOffered = () => buttons().some((button) => button.textContent === "Force close…");

describe("AgentActions", () => {
  it("offers only what the daemon would take", () => {
    const { box, again } = draw(AgentActions, agentDetails({ commands: ["respawn"] }));
    const actions = () =>
      [...box.querySelectorAll(".agent-actions button")].map((b) => b.textContent);
    const offered = [actions()];
    again(agentDetails({ commands: ["close", "relaunch"], agent: { state: "lost" } }));
    offered.push(actions());
    expect(offered).toEqual([["Respawn"], ["Relaunch…", "Remove…"]]);
  });

  it("offers a force close only once a close couldn't be confirmed", () => {
    const { again } = draw(AgentActions, agentDetails());
    const seen = [forceOffered()];
    again(agentDetails({ closeUnconfirmed: true }));
    seen.push(forceOffered());
    expect(seen).toEqual([false, true]);
  });

  it("forces a close only once its dialog is confirmed, not when it is cancelled", () => {
    let forced = 0;
    draw(AgentActions, agentDetails({ closeUnconfirmed: true, onForceClose: () => forced++ }));
    const seen: number[] = [];
    for (const label of ["Cancel", "Force close"]) {
      press("Force close…");
      seen.push(forced);
      answer(label);
      seen.push(forced);
    }
    expect(seen).toEqual([0, 0, 0, 1]);
  });

  it("confirms nothing in a dialog left open once another command is on its way", () => {
    const fresh: boolean[] = [];
    const props = { commands: ["relaunch"] as const, onRelaunch: (f: boolean) => fresh.push(f) };
    const { again } = draw(AgentActions, agentDetails({ ...props, resumable: false }));
    press("Relaunch…");
    again(agentDetails({ ...props, resumable: false, pending: true }));
    press("Relaunch fresh");
    expect(fresh).toEqual([]);
  });

  it("asks for a fresh session only when the last can't be resumed", () => {
    const fresh: boolean[] = [];
    const props = { commands: ["relaunch"] as const, onRelaunch: (f: boolean) => fresh.push(f) };
    const { again } = draw(AgentActions, agentDetails(props));
    press("Relaunch…");
    act(() => document.querySelector<HTMLElement>(".dialog-actions .button-primary")?.click());
    again(agentDetails({ ...props, resumable: false }));
    press("Relaunch…");
    press("Relaunch fresh");
    expect(fresh).toEqual([false, true]);
  });
});
