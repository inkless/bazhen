// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { describe, expect, it } from "vitest";
import { WorktreesSwitch } from "./WorktreesSwitch.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

describe("WorktreesSwitch", () => {
  it("says what it is for, and hands on what it is switched to", () => {
    const asked: boolean[] = [];
    const box = document.createElement("div");
    const root = createRoot(box);
    const onChange = (on: boolean) => void asked.push(on);
    act(() => root.render(createElement(WorktreesSwitch, { isSelected: true, onChange })));
    act(() => box.querySelector<HTMLElement>("[role=switch]")?.click());
    const said = box.textContent;
    act(() => root.unmount());
    expect([said, asked]).toEqual([
      "Git worktree for each taskEach task works in its own copy of the code.",
      [false],
    ]);
  });
});
