// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { ShellDetails, type ShellDetailsProps } from "./ShellDetails.tsx";
import { NOW, shellDetails } from "./shells.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

const onClose = () => Promise.resolve(null);

/** Details of a shell with `over`, its facts by name. */
function draw(over: Partial<ShellDetailsProps["shell"]>) {
  const container = document.body.appendChild(document.createElement("div"));
  const root = createRoot(container);
  roots.push(root);
  const shell = shellDetails(over);
  act(() =>
    root.render(createElement(ShellDetails, { shell, now: NOW, onClose, onRename: onClose })),
  );
  const text = (part: string) => [...container.querySelectorAll(part)].map((e) => e.textContent);
  const values = text("dd");
  return { container, facts: new Map(text("dt").map((name, i) => [name, values[i]])) };
}

describe("ShellDetails", () => {
  it("says where it was opened only once it has gone elsewhere", () => {
    const paths = ["/srv", "/home/dev/src/larkspur", null].map((currentCwd) => {
      const { facts } = draw({ currentCwd });
      return [facts.get("Directory"), facts.get("Opened in")];
    });
    expect(paths).toEqual([
      ["/srv", "/home/dev/src/larkspur"],
      ["/home/dev/src/larkspur", undefined],
      ["/home/dev/src/larkspur", undefined],
    ]);
  });

  it("links an agent's shell to its agent", () => {
    const { container } = draw({ agent: { id: "a1", label: "lark-3" } });
    const link = container.querySelector("a");
    expect([link?.textContent, link?.getAttribute("href")]).toEqual(["lark-3", "/agents/a1"]);
  });

  it("offers Close, and says what runs, only while it runs", () => {
    const shown = (["running", "failed"] as const).map((state) => {
      const { container, facts } = draw({ state, program: "vim" });
      return [facts.get("Running"), container.textContent.includes("Close…")];
    });
    expect(shown).toEqual([
      ["vim", true],
      [undefined, false],
    ]);
  });

  it("offers Rename until it has ended", () => {
    const offered = (["lost", "failed"] as const).map((state) =>
      draw({ state }).container.textContent.includes("Rename"),
    );
    expect(offered).toEqual([true, false]);
  });
});
