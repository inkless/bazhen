// @vitest-environment happy-dom
import { Button } from "@bazhen/web-ui/Button.tsx";
import { type ReactNode, act, createElement, useState } from "react";
import { type Root, createRoot } from "react-dom/client";
import { createPortal, flushSync } from "react-dom";
import { afterEach, describe, expect, it, vi } from "vitest";
import { AppKeysProvider, useAppKey } from "./AppKeys.tsx";
import { NOTHING_SERVED } from "./bindings.ts";
import { PartContext, type PartKeys, type Stop, usePart } from "./part.ts";
import type { PartKeyRow } from "./table.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
  vi.restoreAllMocks();
});

type SongKey = "song.play" | "song.rate" | "song.save" | "song.take" | "song.move" | "song.leave";

const TABLE: readonly PartKeyRow<SongKey>[] = [
  { id: "song.play", chords: ["p"] },
  { id: "song.rate", chords: ["1"], upTo: 5, waits: true },
  { id: "song.save", chords: ["ctrl+enter"], appleChords: ["meta+enter"], waits: true },
  { id: "song.take", chords: ["enter", "space"], waits: true },
  { id: "song.move", chords: ["arrowdown", "arrowup"], repeats: true, inText: "edge" },
  { id: "song.leave", chords: ["escape"], inText: true },
];

type Keys = PartKeys<SongKey>;
type KeysAt = (stop: Stop) => Keys;

function Goto({ done }: { done: () => void }) {
  useAppKey("goto", done);
  return null;
}

function Page({ keysAt, hold, inner }: { keysAt: KeysAt; hold: () => boolean; inner: ReactNode }) {
  const { part, inside } = usePart(keysAt, { hold, table: TABLE });
  return createElement(
    PartContext,
    { value: inside },
    createElement("section", part, createElement("button", { id: "beside" }), inner),
  );
}

const PLAY = { id: "button", "data-stop": "button", children: "Play" };

/** One song, with a button of the app's own, which presses itself by Enter and Space. */
function Song({ keysAt, onPress }: { keysAt: KeysAt; onPress: () => void }) {
  const { part } = usePart(keysAt, { table: TABLE });
  return createElement(
    "article",
    { id: "song", tabIndex: -1, ...part },
    createElement(Button, { ...PLAY, onPress }),
    createElement("input", { id: "name" }),
    createElement("textarea", { id: "words", "data-stop": "words" }),
    createElement("select", { id: "speed" }),
    createElement("textarea", { id: "terminal", className: "xterm-helper-textarea" }),
    createPortal(createElement("button", { id: "menu" }), document.body),
  );
}

/** Presses `key` on what has the id `id`, as a keyboard does: down, and up again if it was given it. */
function pressOn(id: string, key: string, held: KeyboardEventInit = {}) {
  const on = document.getElementById(id);
  act(() => on?.focus());
  const init = { key, code: "", bubbles: true, cancelable: true, ...held };
  const down = new KeyboardEvent("keydown", init);
  act(() => void on?.dispatchEvent(down));
  act(() => void on?.dispatchEvent(new KeyboardEvent("keyup", init)));
  return down;
}

/** Has the field `id` hold `value`, with the caret `at` that place in it. */
function writeIn(id: string, value: string, at: number) {
  const field = document.querySelector<HTMLTextAreaElement>(`#${id}`);
  if (field === null) throw new Error(`no field ${id}`);
  field.value = value;
  field.setSelectionRange(at, at);
}

/** A page of songs around the one that is on, each part with the keys given; `did` is what they did. */
function songs(
  keys: (did: (what: string) => void) => { page?: Keys; song?: Keys; hold?: () => boolean },
) {
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const did: string[] = [];
  const add = (what: string) => void did.push(what);
  const { page = {}, song = {}, hold = () => false } = keys(add);
  const served = { ...NOTHING_SERVED, app: [{ id: "goto", chords: ["p"] }] };
  const draw = (isBound = false) =>
    act(() =>
      root.render(
        createElement(
          AppKeysProvider,
          isBound ? { served } : {},
          createElement(Goto, { done: () => add("goto") }),
          createElement(Page, {
            keysAt: () => page,
            hold,
            inner: createElement(Song, { keysAt: () => song, onPress: () => add("pressed") }),
          }),
        ),
      ),
    );
  draw();
  const pressed = (id: string, key: string, held?: KeyboardEventInit) => {
    const before = did.length;
    pressOn(id, key, held);
    return did.slice(before).join();
  };
  return { press: pressed, draw, did };
}

describe("a part of a page", () => {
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

  it("takes Enter and Space before the button they would press, and leaves it them where it has none", () => {
    const keys = songs((did) => ({ song: { "song.take": () => did("taken") } }));
    const taken = ["Enter", " "].map((key) => keys.press("button", key));
    for (const root of roots.splice(0)) act(() => root.unmount());
    const none = songs(() => ({}));
    expect([taken, ["Enter", " "].map((key) => none.press("button", key))]).toEqual([
      ["taken", "taken"],
      ["pressed", "pressed"],
    ]);
  });

  it("holds a key that waits from the part and from its buttons, and no other", () => {
    let isEarly = true;
    const { press } = songs((did) => ({
      hold: () => isEarly,
      song: { "song.rate": () => did("rated"), "song.play": () => did("one") },
    }));
    const all = () => [press("button", "Enter"), press("song", "2"), press("song", "p")];
    const early = all();
    isEarly = false;
    expect([early, all()]).toEqual([
      ["", "", "one"],
      ["pressed", "rated", "one"],
    ]);
  });

  it("meets what the last draw said, also right after one made at once, and names the stop", () => {
    const did: string[] = [];
    function Counted() {
      const [count, setCount] = useState(0);
      const { part } = usePart(
        (stop) => ({
          "song.play": () => {
            did.push(`${stop} ${count}`);
            flushSync(() => setCount(count + 1));
          },
        }),
        { table: TABLE },
      );
      return createElement(
        "div",
        part,
        createElement("button", { id: "one", "data-stop": "first" }),
      );
    }
    const root = createRoot(document.body.appendChild(document.createElement("div")));
    roots.push(root);
    act(() => root.render(createElement(Counted)));
    const one = document.getElementById("one");
    // Both in one task, with no time between for React to draw by itself.
    act(() => {
      for (let time = 0; time < 2; time++)
        one?.dispatchEvent(
          new KeyboardEvent("keydown", { key: "p", bubbles: true, cancelable: true }),
        );
    });
    expect(did).toEqual(["first 0", "first 1"]);
  });

  it("leaves a text field what types there, but for a key of its own there", () => {
    const { press } = songs((did) => ({
      song: {
        "song.play": () => did("one"),
        "song.save": () => did("save"),
        "song.leave": () => did("left"),
      },
    }));
    const three = (id: string) => [
      press(id, "p"),
      press(id, "Enter", { ctrlKey: true }),
      press(id, "Escape"),
    ];
    expect(["name", "terminal", "menu"].map(three)).toEqual([
      ["", "save", "left"],
      ["", "", ""],
      ["", "", ""],
    ]);
  });

  it("leaves a text field by an arrow only where the caret has no line to go to", () => {
    vi.useFakeTimers();
    const { press, did } = songs((add) => ({ song: { "song.move": (at) => add(`${at}`) } }));
    press("words", "ArrowDown");
    // The browser moves the caret after the press.
    writeIn("words", "two\nlines", 5);
    act(() => void vi.runAllTimers());
    const moved = did.join();
    press("words", "ArrowDown");
    act(() => void vi.runAllTimers());
    vi.useRealTimers();
    expect([moved, did]).toEqual(["", ["0"]]);
  });

  it("tells a key's place among its row's, a digit's up to the last the table has", () => {
    const { press } = songs((did) => ({
      song: { "song.rate": (at) => did(`${at}`), "song.move": (at) => did(`move ${at}`) },
    }));
    const keys = ["1", "5", "6", "0", "ArrowUp"];
    expect(keys.map((key) => press("song", key))).toEqual(["0", "4", "", "", "move 1"]);
  });

  it("does nothing for a held key, but for one that repeats, nor with a modifier or an input method's", () => {
    const { press } = songs((did) => ({
      song: { "song.play": () => did("one"), "song.move": () => did("move") },
    }));
    const held = [{ repeat: true }, { ctrlKey: true }, { shiftKey: true }, { isComposing: true }];
    const did = held.map((one) => press("song", "p", one));
    expect([did, press("song", "ArrowDown", { repeat: true })]).toEqual([["", "", "", ""], "move"]);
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

  it("stays on a field with no caret by an arrow, which picks there", () => {
    vi.useFakeTimers();
    const { press, did } = songs((add) => ({ song: { "song.move": () => add("moved") } }));
    press("speed", "ArrowDown");
    act(() => void vi.runAllTimers());
    vi.useRealTimers();
    expect(did).toEqual([]);
  });

  it("fails on a key that isn't in the table", () => {
    const unlisted = { "song.play": undefined, "song.skip": () => {} };
    const failed = vi.fn<(event: ErrorEvent) => void>((event) => event.preventDefault());
    window.addEventListener("error", failed);
    const { press } = songs(() => ({ song: unlisted }));
    press("song", "p");
    window.removeEventListener("error", failed);
    expect(failed.mock.calls.map(([event]) => event.message)).toEqual([
      'The key "song.skip" isn\'t in the table of keys.',
    ]);
  });
});
