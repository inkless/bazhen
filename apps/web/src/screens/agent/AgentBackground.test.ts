// @vitest-environment happy-dom
import type { BackgroundItem } from "@bazhen/protocol/web";
import { act } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { NOW, ago } from "../fleet/fleet.fixture.ts";
import { AgentBackground } from "./AgentBackground.tsx";
import { backgroundItem } from "./agent.fixture.ts";
import { clear, draw } from "./page.fixture.ts";

afterEach(clear);

const shells = (n: number): BackgroundItem[] =>
  Array.from({ length: n }, (_, i) => backgroundItem("shell", { id: `b${i}` }));

const drawn = (agentId: string, items: BackgroundItem[], asOf: string | null = ago(720)) =>
  draw(AgentBackground, { agentId, background: { items, asOf }, now: NOW });

const press = (button: Element | null) => {
  act(() => {
    button?.dispatchEvent(new MouseEvent("click", { bubbles: true }));
  });
};

const rows = (box: Element) => box.querySelectorAll(".task-rows li").length;

describe("AgentBackground", () => {
  it("lists one or two under how old that word is, or that it is from before a restart", () => {
    const { box } = drawn("agent-1", shells(2));
    const old = drawn("agent-1", shells(1), null).box;
    expect([rows(box), box.querySelector("header")?.textContent]).toEqual([
      2,
      "In the backgroundas of 12m ago",
    ]);
    expect(old.querySelector("header")?.textContent).toBe(
      "In the backgroundas its last turn ended",
    );
  });

  it("folds three or more under how many of each kind there are, until they are opened", () => {
    const { box } = drawn("agent-2", [...shells(2), backgroundItem("job")]);
    const toggle = box.querySelector("h3 button");
    const folded = [rows(box), toggle?.getAttribute("aria-expanded"), toggle?.textContent];
    press(toggle);
    expect(folded).toEqual([
      0,
      "false",
      "In the background 2\u00a0shells, 1\u00a0job · as of 12m ago",
    ]);
    expect([rows(box), toggle?.getAttribute("aria-expanded")]).toEqual([3, "true"]);
  });

  it("stays as the person left it for that agent, and no other", () => {
    const again = (agentId: string) => rows(drawn(agentId, shells(3)).box);
    press(drawn("agent-3", shells(3)).box.querySelector("h3 button"));
    const opened = [again("agent-3"), again("agent-4")];
    press(drawn("agent-3", shells(3)).box.querySelector("h3 button"));
    expect([...opened, again("agent-3")]).toEqual([3, 0, 0]);
  });

  it("shows a command in one line, and all of it at a press", () => {
    const { box } = drawn("agent-5", [
      backgroundItem("shell", { title: "Wait", command: "make a\nmake b" }),
      backgroundItem("subagent", { id: "a1", title: null, command: null }),
    ]);
    const command = () => box.querySelector(".agent-background-more");
    const shut = command()?.hasAttribute("data-open");
    press(box.querySelector("li button"));
    expect([shut, command()?.hasAttribute("data-open"), command()?.textContent]).toEqual([
      false,
      true,
      "make a\nmake b",
    ]);
    // What runs no command has nothing to open.
    expect(box.querySelectorAll("li button")).toHaveLength(1);
    expect(box.querySelectorAll("li")[1]?.textContent).toBe("Unnamedsubagent");
  });

  it("calls a command without words by itself, and says when a job is due", () => {
    const { box } = drawn("agent-6", [
      backgroundItem("shell", { title: null, command: "sleep 60" }),
      backgroundItem("job", { id: "j", title: "Look", command: null, repeats: true }),
    ]);
    const said = [...box.querySelectorAll("li")].map((row) => row.textContent);
    expect(said).toEqual(["sleep 60shell", "LookjobRepeats"]);
  });
});
