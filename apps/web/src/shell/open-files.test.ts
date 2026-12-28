// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { followOpenFiles, openFiles } from "./open-files.ts";
import {
  dropFile,
  hideFile,
  navigate,
  navigateInstead,
  navigateWithin,
  openOver,
  recallFile,
} from "./router.tsx";
import type { RouteOf } from "./routes.ts";

const A: RouteOf<"agent"> = { name: "agent", id: "a" };
const B: RouteOf<"agent"> = { name: "agent", id: "b" };
const at = (file: string) => `/agents/a/files/${file}`;

let stop = () => {};
beforeEach(() => {
  window.history.replaceState(null, "", "/tasks");
  stop = followOpenFiles();
});
afterEach(() => {
  stop();
  window.history.replaceState(null, "", "/");
});

const entry = (): unknown => [window.location.pathname, window.history.state];

describe("the file last open in an agent's Details", () => {
  it("is the one in the address, with the files whose links led to it, whatever opens over it", () => {
    navigate(A);
    navigateWithin({ ...A, file: "x.md" });
    navigateWithin({ ...A, file: "y.md" }, "into");
    navigateWithin({ ...A, file: "z.md" }, "into");
    openOver("cart.png");
    const open = openFiles.of("a");
    navigate(B);
    expect([open, openFiles.of("a"), openFiles.agents()]).toEqual([
      { file: "z.md", openers: [at("x.md"), at("y.md")] },
      { file: "z.md", openers: [at("x.md"), at("y.md")] },
      ["a"],
    ]);
  });

  it("is forgotten once the agent's own Details are gone back to, or by its agent's id", () => {
    navigate({ ...A, file: "x.md" });
    navigateWithin(A, "back");
    const left = openFiles.agents();
    navigate({ ...B, file: "x.md" });
    openFiles.forget("b");
    expect([left, openFiles.agents()]).toEqual([[], []]);
  });

  it("waits at an entry of the agent's own, and is recalled in its place, behind it those who led there", () => {
    navigate({ ...A, file: "x.md" });
    navigateWithin({ ...A, file: "y.md" }, "into");
    navigate(B);
    navigate(A);
    const waiting = entry();
    const steps = window.history.length;
    recallFile("a");
    expect([waiting, entry(), window.history.length - steps]).toEqual([
      [
        "/agents/a",
        { from: "/agents/b", before: ["/tasks", at("x.md"), at("y.md")], stands: "waits" },
      ],
      [at("y.md"), { from: at("x.md"), before: ["/tasks", "/agents/b"], stands: "recalled" }],
      0,
    ]);
  });

  it("waits where the agent stands in for a page that came to nothing", () => {
    navigate({ ...A, file: "x.md" });
    navigate({ name: "shell", id: "gone" });
    navigateInstead(A);
    const waiting = openFiles.agents();
    recallFile("a");
    expect([waiting, window.location.pathname]).toEqual([["a"], at("x.md")]);
  });

  it("waits as Details are hidden, in a step of its own the first time alone", () => {
    navigate({ ...A, file: "x.md" });
    const steps = window.history.length;
    for (let n = 0; n < 3; n += 1) {
      hideFile("a");
      recallFile("a");
    }
    hideFile("a");
    expect([window.location.pathname, openFiles.agents(), window.history.length - steps]).toEqual([
      "/agents/a",
      ["a"],
      1,
    ]);
  });

  it("leaves the agent's own Details, and nothing of it behind them, where it is dropped", () => {
    navigate({ ...A, file: "x.md" });
    navigateWithin({ ...A, file: "y.md" }, "into");
    navigate(B);
    navigate(A);
    recallFile("a");
    dropFile("a");
    recallFile("a");
    expect([entry(), openFiles.agents()]).toEqual([
      ["/agents/a", { from: "/agents/b", before: ["/tasks"] }],
      [],
    ]);
  });
});
