// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createPortal } from "react-dom";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { SENDS, sendOn } from "./send-key.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
  vi.restoreAllMocks();
});

const LINUX = "Mozilla/5.0 (X11; Linux x86_64)";
const MAC = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)";

/** A card on `device` with a field, its Send, another button, a link, and a list drawn outside it. */
function card(device = LINUX) {
  vi.spyOn(navigator, "userAgent", "get").mockReturnValue(device);
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const send = vi.fn<() => void>();
  const reached: string[] = [];
  const onKeyDown = ({ currentTarget }: { currentTarget: Element }) => {
    reached.push(currentTarget.id);
  };
  act(() =>
    root.render(
      createElement(
        "section",
        { id: "card", tabIndex: -1, onKeyDownCapture: (event) => sendOn(event, send) },
        createElement("textarea", { id: "field", onKeyDown }),
        createElement("button", { id: "send", ...SENDS, onKeyDown }),
        createElement("button", { id: "other", onKeyDown }),
        createElement("a", { id: "link", href: "#", onKeyDown }),
        createPortal(createElement("div", { id: "list", tabIndex: 0, onKeyDown }), document.body),
      ),
    ),
  );
  /** Presses Enter on `from`, and gives how often it has sent so far and whether the key was taken. */
  const press = (from: string, held: KeyboardEventInit) => {
    const init = { key: "Enter", bubbles: true, cancelable: true, ...held };
    const event = new KeyboardEvent("keydown", init);
    act(() => void document.getElementById(from)?.dispatchEvent(event));
    return [send.mock.calls.length, event.defaultPrevented];
  };
  return { press, reached };
}

const CTRL = { ctrlKey: true };
const COMMAND = { metaKey: true };

describe("sendOn", () => {
  it("sends by Ctrl and Enter off Apple's keyboards, and by no other modifiers", () => {
    const { press } = card();
    const others = [{}, COMMAND, { ...CTRL, shiftKey: true }, { ...CTRL, altKey: true }];
    expect([others.map((held) => press("field", held)), press("field", CTRL)]).toEqual([
      others.map(() => [0, false]),
      [1, true],
    ]);
  });

  it("sends by ⌘ and Enter on Apple's keyboards, and not by Ctrl", () => {
    const { press } = card(MAC);
    expect([press("field", CTRL), press("field", COMMAND)]).toEqual([
      [0, false],
      [1, true],
    ]);
  });

  it("leaves an input method its Enter, also where only the key's code says it composes", () => {
    const { press } = card();
    expect([
      press("field", { ...CTRL, isComposing: true }),
      press("field", { ...CTRL, keyCode: 229 }),
    ]).toEqual([
      [0, false],
      [0, false],
    ]);
  });

  it("sends once for a held key", () => {
    const { press } = card();
    press("field", CTRL);
    expect(press("field", { ...CTRL, repeat: true })).toEqual([1, true]);
  });

  it("sends from the card and its Send, and keeps the key from another button without sending", () => {
    const { press, reached } = card();
    expect([press("card", CTRL), press("send", CTRL), press("other", CTRL), reached]).toEqual([
      [1, true],
      [2, true],
      [2, true],
      [],
    ]);
  });

  it("leaves the key to a link, and to a list the card opened outside it", () => {
    const { press, reached } = card();
    expect([press("link", CTRL), press("list", CTRL), reached]).toEqual([
      [0, false],
      [0, false],
      ["link", "list"],
    ]);
  });
});
