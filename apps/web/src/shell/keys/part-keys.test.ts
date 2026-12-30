// @vitest-environment happy-dom
import { type KeyboardEvent, act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { createPortal } from "react-dom";
import { afterEach, describe, expect, it, vi } from "vitest";
import { AppKeysProvider, useAppKey } from "./AppKeys.tsx";
import { NOTHING_SERVED } from "./bindings.ts";
import { type PartKeys, isWaitingKey, takePartKey } from "./part-keys.ts";
import type { PartKeyRow } from "./table.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
  vi.restoreAllMocks();
});

type SongKey = "song.play" | "song.rate" | "song.save";

const TABLE: readonly PartKeyRow<SongKey>[] = [
  { id: "song.play", chords: ["p"] },
  { id: "song.rate", chords: ["1"], upTo: 5, waits: true },
  { id: "song.save", chords: ["ctrl+enter"], appleChords: ["meta+enter"], waits: true },
];

function Goto({ done }: { done: () => void }) {
  useAppKey("goto", done);
  return null;
}

const on = (part: PartKeys<SongKey>) => (event: KeyboardEvent) => takePartKey(event, part, TABLE);

/** A page of songs around the one that is on, each part with the keys given; `did` is what they did. */
function songs(keys: (did: (what: string) => void) => { page?: object; song?: object }) {
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const did: string[] = [];
  const add = (what: string) => did.push(what);
  const { page = {}, song = {} } = keys(add);
  const served = { ...NOTHING_SERVED, app: [{ id: "goto", chords: ["p"] }] };
  const draw = (isBound = false) =>
    act(() =>
      root.render(
        createElement(
          AppKeysProvider,
          isBound ? { served } : {},
          createElement(Goto, { done: () => add("goto") }),
          createElement(
            "section",
            { onKeyDown: on(page) },
            createElement("button", { id: "beside" }),
            createElement(
              "article",
              { id: "song", tabIndex: -1, onKeyDown: on(song) },
              createElement("input", { id: "name" }),
              createElement("textarea", { id: "terminal", className: "xterm-helper-textarea" }),
              createPortal(createElement("button", { id: "menu" }), document.body),
            ),
          ),
        ),
      ),
    );
  draw();
  /** Presses `key` with focus on `id`, answering what it did. */
  const press = (id: string, key: string, held: KeyboardEventInit = {}) => {
    const before = did.length;
    const init = { key, code: "", bubbles: true, cancelable: true, ...held };
    act(() => document.getElementById(id)?.focus());
    act(() => void document.getElementById(id)?.dispatchEvent(new KeyboardEvent("keydown", init)));
    return did.slice(before).join();
  };
  return { press, draw };
}

describe("takePartKey", () => {
  it("asks the part nearest to focus first, and the one around it for what that leaves", () => {
    const { press } = songs((did) => ({
      page: { "song.play": () => did("all"), "song.save": () => did("save all") },
      song: { "song.play": () => did("one"), "song.save": undefined },
    }));
    const ctrl = { ctrlKey: true };
    expect([press("song", "p"), press("beside", "p"), press("song", "Enter", ctrl)]).toEqual([
      "one",
      "all",
      "save all",
    ]);
  });

  it("tells a digit's place, up to the last the table has", () => {
    const { press } = songs((did) => ({ song: { "song.rate": (at: number) => did(`${at}`) } }));
    expect(["1", "5", "6", "0"].map((key) => press("song", key))).toEqual(["0", "4", "", ""]);
  });

  it("does nothing for a held key, one with a modifier or an input method's", () => {
    const { press } = songs((did) => ({ song: { "song.play": () => did("one") } }));
    const held = [{ repeat: true }, { ctrlKey: true }, { shiftKey: true }, { isComposing: true }];
    expect(held.map((one) => press("song", "p", one))).toEqual(["", "", "", ""]);
  });

  it("takes the key of Apple's keyboards there, and the others' elsewhere", () => {
    const { press } = songs((did) => ({ song: { "song.save": () => did("save") } }));
    const both = () =>
      [{ ctrlKey: true }, { metaKey: true }].map((held) => press("song", "Enter", held));
    const elsewhere = both();
    vi.spyOn(navigator, "userAgent", "get").mockReturnValue("Mozilla/5.0 (Macintosh)");
    expect([elsewhere, both()]).toEqual([
      ["save", ""],
      ["", "save"],
    ]);
  });

  it("comes after the app's own keys", () => {
    const { press, draw } = songs((did) => ({ song: { "song.play": () => did("one") } }));
    const before = press("song", "p");
    draw(true);
    expect([before, press("song", "p")]).toEqual(["one", "goto"]);
  });

  it("leaves a text field what types there, a terminal every key, and a menu its own", () => {
    const { press } = songs((did) => ({
      song: { "song.play": () => did("one"), "song.save": () => did("save") },
    }));
    const both = (id: string) => [press(id, "p"), press(id, "Enter", { ctrlKey: true })];
    expect(["name", "terminal", "menu"].map(both)).toEqual([
      ["", "save"],
      ["", ""],
      ["", ""],
    ]);
  });

  it("fails on a key that isn't in the table", () => {
    const failed = vi.fn<(event: ErrorEvent) => void>((event) => event.preventDefault());
    window.addEventListener("error", failed);
    const { press } = songs((did) => ({ song: { "song.skip": () => did("skip") } }));
    press("song", "p");
    window.removeEventListener("error", failed);
    expect(failed.mock.calls.map(([event]) => event.message)).toEqual([
      'The key "song.skip" isn\'t in the table of keys.',
    ]);
  });
});

it("says which keys wait, but not of one that types text", () => {
  const seen: boolean[] = [];
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const onKeyDown = (event: KeyboardEvent) => void seen.push(isWaitingKey(event, TABLE));
  act(() =>
    root.render(createElement("div", { onKeyDown }, createElement("p"), createElement("input"))),
  );
  for (const [where, key] of [
    ["p", "p"],
    ["p", "3"],
    ["input", "3"],
  ] as const) {
    const event = new KeyboardEvent("keydown", { key, bubbles: true });
    act(() => void document.querySelector(where)?.dispatchEvent(event));
  }
  expect(seen).toEqual([false, true, false]);
});
