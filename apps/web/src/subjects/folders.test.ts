// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { useRecentFolders } from "./folders.ts";
import { fakeSubjects } from "./subjects.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

const row = (id: string, folder: unknown) => ({ id, folder, usedAt: "2026-12-20T10:00:00Z" });

describe("useRecentFolders", () => {
  it("gives the folders in the daemon's order, leaving out one it can't read", () => {
    const fake = fakeSubjects(() => undefined);
    const seen: ReturnType<typeof useRecentFolders>[] = [];
    const root = createRoot(document.createElement("div"));
    roots.push(root);
    const Probe = () => {
      seen.push(useRecentFolders());
      return null;
    };
    act(() => root.render(createElement(fake.Provide, null, createElement(Probe))));
    const folders = [row("dir_2", "/src/wren"), row("dir_3", 7), row("dir_1", "/src/lark")];
    const asked = fake.sent.filter((s) => s.type === "open");
    for (const { sub } of asked) act(() => fake.view(sub, { fields: {}, lists: { folders } }));
    expect([asked.map((s) => s.view), seen.at(-1)]).toEqual([
      ["recent_folders"],
      expect.objectContaining({
        data: [
          expect.objectContaining({ folder: "/src/wren" }),
          expect.objectContaining({ folder: "/src/lark" }),
        ],
      }),
    ]);
  });
});
