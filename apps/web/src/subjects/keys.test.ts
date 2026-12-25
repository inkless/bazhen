// @vitest-environment happy-dom
import type { ViewBody } from "@bazhen/protocol/web";
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import type { Async } from "../store/async.ts";
import { type ServedKeys, useKeys } from "./keys.ts";
import { fakeSubjects } from "./subjects.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

const GOTO = { id: "goto", chords: ["mod+j"] };
const TEXT = { id: "ctrl+j", text: "s3cret" };
const PROBLEM = { id: "0", key: "keys.app.Goto", problem: "not a name" };
const BODY: ViewBody = {
  fields: { problemCount: 21, keysFileLeft: true },
  lists: { app: [GOTO], terminal: [TEXT], problems: [PROBLEM] },
};

function Seen({ seen }: { seen: Async<ServedKeys>[] }) {
  seen.push(useKeys());
  return null;
}

/** What `useKeys` answers over a fake client, each time it renders. */
function mount() {
  const fake = fakeSubjects();
  const seen: Async<ServedKeys>[] = [];
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  act(() => root.render(createElement(fake.Provide, null, createElement(Seen, { seen }))));
  return { fake, seen };
}

describe("useKeys", () => {
  it("holds what [keys] says as the daemon serves it, and each change of it", () => {
    const { fake, seen } = mount();
    act(() => fake.view(1, BODY));
    const first = seen.at(-1);
    act(() =>
      fake.changes(1, [{ op: "put", list: "app", row: { id: "goto", chords: ["mod+p"] } }]),
    );
    const changed = seen.at(-1);
    const data = {
      app: [GOTO],
      terminal: [TEXT],
      problems: [PROBLEM],
      problemCount: 21,
      keysFileLeft: true,
    };
    expect([fake.opened(1).view, seen[0], first, changed]).toEqual([
      "keys",
      { status: "loading" },
      { status: "ready", stale: false, data },
      { status: "ready", stale: false, data: { ...data, app: [{ ...GOTO, chords: ["mod+p"] }] } },
    ]);
  });

  it("leaves out a row it can't read, and logs none of what it holds", () => {
    const { fake, seen } = mount();
    const odd = { id: "s3cret", chords: "mod+k" };
    act(() => fake.view(1, { ...BODY, lists: { app: [odd, GOTO], problems: [] } }));
    expect([seen.at(-1), fake.logged, JSON.stringify(fake.details).includes("s3cret")]).toEqual([
      {
        status: "ready",
        stale: false,
        data: { app: [GOTO], terminal: [], problems: [], problemCount: 21, keysFileLeft: true },
      },
      ["a row of keys couldn't be read; it's left out"],
      false,
    ]);
  });

  it("leaves out a terminal's chord it can't read, and logs none of its text", () => {
    const { fake, seen } = mount();
    const odd = { id: "ctrl+k", text: ["s3cret"] };
    act(() => fake.view(1, { ...BODY, lists: { app: [], terminal: [odd, TEXT], problems: [] } }));
    expect([seen.at(-1), fake.logged, JSON.stringify(fake.details).includes("s3cret")]).toEqual([
      expect.objectContaining({
        data: { app: [], terminal: [TEXT], problems: [], problemCount: 21, keysFileLeft: true },
      }),
      ["a row of keys couldn't be read; it's left out"],
      false,
    ]);
  });

  it("gives no problem count for one it can't read, and logs it", () => {
    const { fake, seen } = mount();
    act(() => fake.view(1, { ...BODY, fields: { problemCount: "21" } }));
    expect([seen.at(-1), fake.logged]).toEqual([
      expect.objectContaining({
        data: {
          app: [GOTO],
          terminal: [TEXT],
          problems: [PROBLEM],
          problemCount: null,
          keysFileLeft: false,
        },
      }),
      ["the fields of keys couldn't be read"],
    ]);
  });
});
