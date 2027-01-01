// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { LEAD, presetDefinition } from "../../subjects/presets.fixture.ts";
import { AgentLine, type AgentLineProps } from "./AgentLine.tsx";
import { fleetLine } from "./fleet.fixture.ts";
import type { FleetLine } from "./line.ts";

const draw = (line: FleetLine, current = false) =>
  renderToStaticMarkup(createElement(AgentLine, { line, delta: "12s", current }));

const attribute = (markup: string, name: string) =>
  new RegExp(`<button [^>]*${name}="([^"]*)"`).exec(markup)?.[1];

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

/** The line's button's label, which is its accessible name, and the text it shows. */
function named(line: FleetLine) {
  const container = document.createElement("div");
  const root = createRoot(container);
  act(() => root.render(createElement(AgentLine, { line, delta: "12s" })));
  const button = container.querySelector("button");
  const said = [button?.getAttribute("aria-label"), button?.textContent];
  act(() => root.unmount());
  return said;
}

/** What each of `parts` of a line says: its title and its preset, unless given. */
function texts(props: AgentLineProps, parts = [".agent-line-title", ".agent-line-preset"]) {
  const container = document.createElement("div");
  const root = createRoot(container);
  act(() => root.render(createElement(AgentLine, props)));
  const said = parts.map((part) => container.querySelector(part)?.textContent);
  act(() => root.unmount());
  return said;
}

/** Presses the pin of a pinned line by `pointerType`: what it asked for. */
function pinPressed(pointerType: string) {
  const container = document.body.appendChild(document.createElement("div"));
  const root = createRoot(container);
  const [onOpen, onUnpin] = [vi.fn<(id: string) => void>(), vi.fn<(line: FleetLine) => void>()];
  const line = fleetLine("a", { name: "lark-3", pinned: true });
  act(() => root.render(createElement(AgentLine, { line, delta: "12s", onOpen, onUnpin })));
  const pin = container.querySelector(".pin-mark-unpin button");
  const init = { bubbles: true, pointerId: 1, pointerType, width: 1, height: 1, button: 0 };
  act(() => {
    pin?.dispatchEvent(new PointerEvent("pointerdown", init));
    pin?.dispatchEvent(new PointerEvent("pointerup", init));
    pin?.dispatchEvent(new PointerEvent("click", { ...init, detail: 1 }));
  });
  act(() => root.unmount());
  container.remove();
  return { opened: onOpen.mock.calls, unpinned: onUnpin.mock.calls.map(([{ id }]) => id) };
}

describe("AgentLine", () => {
  it("is named by the agent's own name after an @, read out as an agent's, or its label with none", () => {
    const nameless = fleetLine("a", { name: "", label: "lark (3f9a2c)" });
    expect([named(fleetLine("LK-214")), named(nameless)]).toEqual([
      ["agent LK-214, working", "@LK-214"],
      ["lark (3f9a2c), working", "lark (3f9a2c)"],
    ]);
  });

  it("is described by its preset, its headline, its model, then its context in words", () => {
    const markup = draw(fleetLine("lark-3", { contextUsedPercent: 41.4 }));
    const [preset, headline, model, context] = String(attribute(markup, "aria-describedby")).split(
      " ",
    );
    expect(markup).toContain(`id="${preset}">Worker<`);
    expect(markup).toContain(`id="${headline}">Writing the merge step`);
    expect(markup).toContain(`id="${model}">Opus 5.6<`);
    expect(markup).toContain(`<span hidden="" id="${context}">Context 41% used</span>`);
  });

  it("says that it works on another computer after its preset, and in its description", () => {
    const markup = draw(fleetLine("lark-3", { remote: true }));
    const [, remote] = String(attribute(markup, "aria-describedby")).split(" ");
    expect(markup).toContain(`<span class="remote-tag" id="${remote}">remote</span>`);
    expect(draw(fleetLine("lark-3"))).not.toContain("remote");
  });

  it("says its preset and that it is remote beside its name, not under it", () => {
    const [who, foot] = texts({ line: fleetLine("lark-3", { remote: true }), delta: "12s" }, [
      ".agent-line-who",
      ".agent-line-foot",
    ]);
    expect(who).toBe("@lark-3Workerremote");
    expect(foot).not.toMatch(/Worker|remote/);
  });

  it("says what it left running after its state, to a screen reader too", () => {
    const line = fleetLine("lark-3", { activity: "idle" });
    const props = { line, delta: "12s", left: ", 1 shell running" };
    expect(texts(props, [".agent-line-word"])).toEqual(["idle, 1 shell running"]);
    expect(renderToStaticMarkup(createElement(AgentLine, props))).toContain(
      'aria-label="agent lark-3, idle, 1 shell running"',
    );
  });

  it("says the project it is given after its preset, not in its label, and in its description", () => {
    const props = { line: fleetLine("lark-3"), delta: "12s", project: "fernhill" };
    const markup = renderToStaticMarkup(createElement(AgentLine, props));
    const [, project] = String(attribute(markup, "aria-describedby")).split(" ");
    expect(markup).toContain(`id="${project}">fernhill<`);
    const bare = { ...props, line: fleetLine("lark-3", { labels: {} }) };
    const parts = [".agent-line-preset + .agent-line-project", ".agent-line-who"];
    expect([texts(props, parts), texts(bare, parts)]).toEqual([
      ["fernhill", "@lark-3Workerfernhill"],
      [undefined, "@lark-3fernhill"],
    ]);
    expect(attribute(markup, "aria-label")).toBe("agent lark-3, working");
  });

  it("draws a pin, which its description says first, while it is pinned", () => {
    const markup = draw(fleetLine("lark-3", { pinned: true }));
    const [pin] = String(attribute(markup, "aria-describedby")).split(" ");
    expect(markup).toMatch(new RegExp(`id="${pin}"><svg[^>]*aria-label="Pinned"`));
    expect(draw(fleetLine("lark-3"))).not.toContain("Pinned");
  });

  it("has a button on its pin that says whom it unpins, and is no tab stop", () => {
    const [pinned, not] = [true, false].map((isPinned) => {
      const line = fleetLine("a", { name: "lark-3", pinned: isPinned });
      const props = { line, delta: "12s", onUnpin: () => undefined };
      return renderToStaticMarkup(createElement(AgentLine, props));
    });
    expect(pinned).toMatch(/<button (?=[^>]*tabindex="-1")[^>]*aria-label="Unpin @lark-3"/i);
    expect(pinned).toContain('aria-label="Pinned"');
    expect(not).not.toContain("Unpin");
  });

  it("asks to unpin at a mouse's press of the pin, and opens at a finger's, as beside it", () => {
    expect([pinPressed("mouse"), pinPressed("touch")]).toEqual([
      { opened: [], unpinned: ["a"] },
      { opened: [["a"]], unpinned: [] },
    ]);
  });

  it("has no description, and draws none of it, with no role, no headline and no context", () => {
    const bare = { labels: {}, headline: null, model: null, contextUsedPercent: null };
    const markup = draw(fleetLine("lark-3", bare));
    expect([
      attribute(markup, "aria-describedby"),
      markup.includes("agent-line-headline"),
      markup.includes("agent-line-figures"),
    ]).toEqual([undefined, false, false]);
  });

  it("says its model beside its percent, and either alone where the other isn't known", () => {
    const figures = [{}, { model: null }, { contextUsedPercent: null }].map((over) =>
      texts({ line: fleetLine("a", over), delta: "12s" }, [".agent-line-model", ".meter-figure"]),
    );
    expect(figures).toEqual([
      ["Opus 5.6", "41%"],
      [undefined, "41%"],
      ["Opus 5.6", undefined],
    ]);
  });

  it("draws the icon of the role's file in its color, hidden from a screen reader", () => {
    const markup = renderToStaticMarkup(
      createElement(AgentLine, { line: fleetLine("a"), preset: LEAD, delta: "12s" }),
    );
    expect(markup).toMatch(
      /<span class="preset-icon" data-color="purple"><svg aria-hidden="true" [^>]*>.*?<button/,
    );
  });

  it("draws no icon it doesn't know, and one it knows in the text's color for a color it doesn't", () => {
    const [unknown, uncolored] = ["rocket", "flag"].map((icon) => {
      const preset = presetDefinition("qa", { icon, color: "teal" });
      return renderToStaticMarkup(
        createElement(AgentLine, { line: fleetLine("a"), preset, delta: "12s" }),
      );
    });
    expect(unknown).not.toContain("<svg");
    expect(uncolored).toContain('<span class="preset-icon"><svg');
  });

  it("draws an icon by the file and by no role's name, and none for a role that is gone", () => {
    const icons = ["lead", "worker", "reviewer", "coordinator"].flatMap((key) => {
      const line = fleetLine("a", { labels: { preset: key } });
      const presets = [undefined, presetDefinition(key), presetDefinition(key, { icon: "eye" })];
      return presets.map((preset) =>
        renderToStaticMarkup(createElement(AgentLine, { line, preset, delta: "12s" })).includes(
          "preset-icon",
        ),
      );
    });
    expect(icons).toEqual(Array.from({ length: 4 }, () => [false, false, true]).flat());
  });

  it("is the current page only when it is the open agent", () => {
    expect([
      attribute(draw(fleetLine("a"), true), "aria-current"),
      attribute(draw(fleetLine("a")), "aria-current"),
    ]).toEqual(["page", undefined]);
  });

  it("is marked ended once closed or failed to start, and not before", () => {
    expect(
      (["closed", "failed", "exited", "running"] as const).map((state) =>
        draw(fleetLine("a", { state })).includes("data-ended"),
      ),
    ).toEqual([true, true, false, false]);
  });
});
