// @vitest-environment happy-dom
import { act } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { AgentActions } from "./AgentActions.tsx";
import { agentDetails, listedLauncher } from "./agent.fixture.ts";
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

/** The words for a first start through a launcher, and for one through a launcher that changed. */
const runs = (action: string) => `${action} runs wrapper claude.`;
const changed = (action: string) =>
  `The launcher claude-gateway has changed since you last started it. ${action} now runs wrapper claude.`;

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

  it("says what a first start through a launcher does, by a respawn and in a relaunch's dialog", () => {
    const said = [
      listedLauncher(),
      listedLauncher({ started: "changed" }),
      listedLauncher({ started: "yes" }),
      listedLauncher({ problem: "its command is empty" }),
    ].map((launcher) => {
      const { box } = draw(
        AgentActions,
        agentDetails({ commands: ["respawn", "relaunch"], launcher }),
      );
      const respawn = box.querySelector(".agent-actions p")?.textContent;
      press("Relaunch…");
      const relaunch = document.querySelector("[role=alertdialog]")?.textContent;
      clear();
      return [respawn, relaunch?.match(/new terminal\.(.*)Cancel/u)?.[1]];
    });
    expect(said).toEqual([
      [runs("Respawn"), ` ${runs("Relaunch")}`],
      [changed("Respawn"), ` ${changed("Relaunch")}`],
      [undefined, ""],
      [undefined, ""],
    ]);
  });

  it("starts it again with the digest of the launcher it shows, and not before that is read", () => {
    const seen: unknown[] = [];
    const props = {
      commands: ["respawn", "relaunch"] as const,
      onRespawn: (digest: unknown) => seen.push(digest),
      onRelaunch: (digest: unknown) => seen.push(digest),
    };
    const { box, again } = draw(AgentActions, agentDetails({ ...props, isReadingLauncher: true }));
    const off = () => [...box.querySelectorAll("button")].map((b) => b.disabled);
    const reading = off();
    again(agentDetails({ ...props, launcher: listedLauncher({ digest: "d1" }) }));
    const read = off();
    press("Respawn");
    press("Relaunch…");
    answer("Relaunch");
    expect([reading, read, seen]).toEqual([
      [true, true],
      [false, false],
      ["d1", "d1"],
    ]);
  });

  it("asks of the agent by its name, after an @, in each of its dialogs", () => {
    draw(AgentActions, agentDetails({ commands: ["relaunch", "close"], closeUnconfirmed: true }));
    const asked = ["Relaunch…", "Close…", "Force close…"].map((trigger) => {
      press(trigger);
      const title = document.querySelector("[role=alertdialog] h2")?.textContent;
      answer("Cancel");
      return title;
    });
    expect(asked).toEqual([
      "Relaunch agent @lark-3?",
      "Close agent @lark-3?",
      "Force close agent @lark-3?",
    ]);
  });

  it("says what a restart through a changed launcher runs, by the button or in its dialog", () => {
    const said = (["idle", "working"] as const).map((activity) => {
      const { box } = draw(
        AgentActions,
        agentDetails({
          commands: ["restart"],
          activity,
          launcher: listedLauncher({ started: "changed" }),
        }),
      );
      const beside = box.querySelector(".agent-actions p")?.textContent;
      press("Restart…");
      const inDialog = document.querySelector("[role=alertdialog]")?.textContent;
      clear();
      return [beside, inDialog?.includes(changed("Restart"))];
    });
    expect(said).toEqual([
      [changed("Restart"), undefined],
      [undefined, true],
    ]);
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
    const props = {
      commands: ["relaunch"] as const,
      onRelaunch: (_: unknown, f: boolean) => fresh.push(f),
    };
    const { again } = draw(AgentActions, agentDetails({ ...props, resumable: false }));
    press("Relaunch…");
    again(agentDetails({ ...props, resumable: false, pending: true }));
    press("Relaunch fresh");
    expect(fresh).toEqual([]);
  });

  it("asks for a fresh session only when the last can't be resumed", () => {
    const fresh: boolean[] = [];
    const props = {
      commands: ["relaunch"] as const,
      onRelaunch: (_: unknown, f: boolean) => fresh.push(f),
    };
    const { again } = draw(AgentActions, agentDetails(props));
    press("Relaunch…");
    act(() => document.querySelector<HTMLElement>(".dialog-actions .button-primary")?.click());
    again(agentDetails({ ...props, resumable: false }));
    press("Relaunch…");
    press("Relaunch fresh");
    expect(fresh).toEqual([false, true]);
  });
});
