// @vitest-environment happy-dom
import { afterEach, expect, it, vi } from "vitest";
import { holdPress } from "./hold-press.ts";

const DRAG = "\x1b[<32;4;2M";
const WHEEL = "\x1b[<64;3;4M";
const [LEFT, RIGHT] = [1, 2];

afterEach(() => document.body.replaceChildren());

/** A terminal's box, whose presses only take it while `takes.only` says so. */
function pressable() {
  const host = document.createElement("div");
  document.body.append(host);
  const takes = { only: true };
  const released = vi.fn<() => void>();
  const hold = holdPress(host, () => takes.only, released);
  const mouse = (type: string, buttons: number) =>
    host.dispatchEvent(new MouseEvent(type, { buttons, bubbles: true }));
  return { takes, hold, mouse, released };
}

it("holds back a press, and not the wheel turned in it", () => {
  const { hold, mouse } = pressable();
  const before = hold.holdsBack(DRAG);
  mouse("mousedown", LEFT);
  expect([before, hold.holdsBack(DRAG), hold.holdsBack(WHEEL)]).toEqual([false, true, false]);
});

it("holds back the release, as the document's own listeners report it", () => {
  const { hold, mouse } = pressable();
  const seen: boolean[] = [];
  const report = () => seen.push(hold.holdsBack(DRAG));
  document.addEventListener("mouseup", report);
  mouse("mousedown", LEFT);
  mouse("mouseup", 0);
  document.removeEventListener("mouseup", report);
  expect([seen, hold.holdsBack(DRAG)]).toEqual([[true], false]);
});

it("goes on holding a press back as another button comes and goes, once the terminal is taken", () => {
  const { takes, hold, mouse } = pressable();
  mouse("mousedown", LEFT);
  takes.only = false;
  mouse("mousedown", LEFT | RIGHT);
  const both = hold.holdsBack(DRAG);
  mouse("mouseup", LEFT);
  expect([both, hold.holdsBack(DRAG)]).toEqual([true, true]);
});

it("lets the next press through though the last one's release never came", () => {
  const { takes, hold, mouse } = pressable();
  mouse("mousedown", LEFT);
  takes.only = false;
  mouse("mousedown", LEFT);
  expect(hold.holdsBack(DRAG)).toBe(false);
});

it("says once that a press kept from the program is over, and of no other", () => {
  const { hold, mouse, released } = pressable();
  mouse("mousedown", LEFT);
  mouse("mouseup", 0);
  const unheard = released.mock.calls.length;
  mouse("mousedown", RIGHT);
  hold.holdsBack(DRAG);
  const down = released.mock.calls.length;
  mouse("mouseup", 0);
  mouse("mousemove", 0);
  mouse("mousedown", LEFT);
  mouse("mouseup", 0);
  expect([unheard, down, released.mock.calls.length]).toEqual([0, 0, 1]);
});

it("holds nothing back once detached", () => {
  const { hold, mouse } = pressable();
  hold.detach();
  mouse("mousedown", LEFT);
  expect(hold.holdsBack(DRAG)).toBe(false);
});
