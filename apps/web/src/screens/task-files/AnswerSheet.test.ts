// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AnswerSheet, type AnswerSheetProps } from "./AnswerSheet.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

let root: Root;
let element: HTMLElement;
let room: HTMLElement;
beforeEach(() => {
  element = document.createElement("div");
  room = document.createElement("div");
  Object.defineProperty(room, "clientHeight", { value: 700 });
  document.body.append(element);
  root = createRoot(element);
});
afterEach(() => {
  vi.restoreAllMocks();
  act(() => root.unmount());
  element.remove();
});

const sheet = () => element.querySelector<HTMLElement>(".answers-sheet");
const height = () => sheet()?.dataset.at;
const press = (selector: string) =>
  act(async () => element.querySelector<HTMLElement>(selector)?.click());

function drawn() {
  const onCover = vi.fn<(px: number) => void>();
  let props: AnswerSheetProps = {
    room: { current: room },
    count: "1 of 3 answered",
    opens: "Answer",
    isReady: false,
    hand: { number: 1, goes: false },
    onCover,
    middle: createElement("textarea"),
    rest: createElement("button", { className: "more" }),
    foot: "Send",
  };
  const draw = (over: Partial<AnswerSheetProps> = {}) => {
    props = { ...props, ...over };
    act(() => root.render(createElement(AnswerSheet, props)));
  };
  draw();
  return { draw, onCover };
}

const touch = ([right, down]: readonly [number, number]) => ({
  clientX: 100 + right,
  clientY: 300 + down,
});

/** Drags a finger from `on` through `moves`, each so many px right and down from its start, 100 ms apart. */
function drag(on: Element | null, ...moves: (readonly [number, number])[]) {
  let at = 1000;
  const send = (type: string, touches: object[]) => {
    const event = new Event(type, { bubbles: true, cancelable: true });
    Object.defineProperty(event, "touches", { value: touches });
    Object.defineProperty(event, "timeStamp", { value: (at += 100) });
    act(() => void on?.dispatchEvent(event));
    return event.defaultPrevented;
  };
  send("touchstart", [touch([0, 0])]);
  const taken = moves.map((move) => send("touchmove", [touch(move)]));
  const held = sheet()?.style.translate;
  send("touchend", []);
  return { taken, held };
}

/** What the button in its bar says. */
const inBar = () => element.querySelector(".answers-low button")?.textContent;

/** Whether each part of it takes no keys. */
const areShut = () =>
  [".answers-middle", ".answers-rest", ".answers-foot"].map((one) =>
    element.querySelector(one)?.hasAttribute("inert"),
  );

describe("the answers' sheet over a page", () => {
  it("is a bar until its button, or its handle, brings it up, and Escape takes it down", async () => {
    drawn();
    const seen = [height()];
    for (const selector of [".answers-low button", ".answers-handle", ".answers-handle"]) {
      await press(selector);
      seen.push(height());
    }
    expect(seen).toEqual(["low", "half", "full", "low"]);
    await press(".answers-handle");
    act(() => {
      sheet()?.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    });
    expect(height()).toBe("low");
  });

  it("comes up for a decision pressed in the page, and gives way to the page as one is gone to", async () => {
    const { draw } = drawn();
    draw({ hand: { number: 2, goes: true } });
    expect(height()).toBe("low");
    draw({ hand: { number: 2, goes: false } });
    expect(height()).toBe("half");
    await press(".answers-handle");
    draw({ hand: { number: 3, goes: true } });
    expect(height()).toBe("half");
  });

  it("leads to what sends the answers from low and half, once all are there", async () => {
    const { draw } = drawn();
    draw({ isReady: true });
    const said = [inBar()];
    draw({ hand: { number: 2, goes: false } });
    said.push(height(), inBar());
    await press(".answers-low button");
    said.push(height(), inBar());
    expect(said).toEqual(["Review and send", "half", "Review and send", "full", "Close"]);
  });

  it("covers the page's foot by what of it is seen, and no more once it is full", async () => {
    const { onCover } = drawn();
    expect(onCover.mock.lastCall).toEqual([66]);
    await press(".answers-low button");
    const half = onCover.mock.lastCall;
    await press(".answers-handle");
    expect(onCover.mock.lastCall).toEqual(half);
  });

  it("follows a finger up and down, and rests where that lets go of it", () => {
    drawn();
    const { taken, held } = drag(sheet(), [0, -300], [0, -600]);
    expect([taken, held, height()]).toEqual([[true, true], "0 24px", "full"]);
    drag(sheet(), [0, 300], [0, 640]);
    expect(height()).toBe("low");
  });

  it("leaves a finger that goes sideways, or is on a field, to the browser", () => {
    drawn();
    expect(drag(sheet(), [40, 5], [40, -300]).taken).toEqual([false, false]);
    expect(drag(element.querySelector("textarea"), [0, -300]).taken).toEqual([false]);
    expect(height()).toBe("low");
  });

  it("lets go of its field as a finger brings it down to half, so that the next tap there has it full again", async () => {
    vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(200);
    drawn();
    const field = element.querySelector("textarea");
    const tap = () => act(async () => field?.focus());
    await press(".answers-low button");
    await tap();
    const seen = [height()];
    drag(sheet(), [0, 420], [0, 424]);
    seen.push(height());
    await tap();
    expect([...seen, height()]).toEqual(["full", "half", "full"]);
  });

  it("takes the keys only of what of it is seen", async () => {
    drawn();
    expect(areShut()).toEqual([true, true, true]);
    await press(".answers-low button");
    expect(areShut()).toEqual([false, true, true]);
    await act(async () => element.querySelector("textarea")?.focus());
    expect([height(), areShut()]).toEqual(["full", [false, false, false]]);
  });
});
