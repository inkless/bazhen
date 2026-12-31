import { describe, expect, it } from "vitest";
import { type FramePress, frameKeys } from "./frame-keys.ts";

const press = (but: Partial<FramePress> = {}): FramePress => ({
  type: "keyDown",
  key: "{",
  code: "BracketLeft",
  shift: true,
  control: true,
  meta: false,
  alt: false,
  isAutoRepeat: false,
  ...but,
});
const CONTROL = press({ key: "Control", code: "ControlLeft", shift: false });

/** Waits until the page has answered. */
const told = () => new Promise((done) => setTimeout(done));

/** The keys over a page that answers `said`, with what it was given. */
function over(said: () => Promise<unknown>) {
  const given: string[] = [];
  const keys = frameKeys({ ask: said, give: (event) => given.push(event) });
  return { keys, given };
}

describe("frameKeys", () => {
  it("gives the page a press it takes, by where its key sits or by its name, and its letting go", async () => {
    const { keys, given } = over(() =>
      Promise.resolve(["ctrl+shift+BracketLeft", "ctrl+shift+arrowdown"]),
    );
    const down = press({ key: "ArrowDown", code: "ArrowDown" });
    expect(keys.takes(CONTROL)).toBe(false);
    await told();
    expect([
      keys.takes(press()),
      keys.takes(down),
      keys.takes(press({ type: "keyUp" })),
      given.length,
    ]).toEqual([true, true, false, 3]);
    expect(given[0]).toBe(
      'dispatchEvent(new KeyboardEvent("keydown",{"key":"{","code":"BracketLeft","ctrlKey":true,"altKey":false,"shiftKey":true,"metaKey":false,"repeat":false,"bubbles":true,"cancelable":true}))',
    );
    expect(given[2]).toContain('"keyup"');
  });

  it("leaves the frame every other press: another chord, and one the page takes no longer", async () => {
    let said = ["ctrl+shift+BracketLeft"];
    const { keys, given } = over(() => Promise.resolve(said));
    keys.takes(CONTROL);
    await told();
    const others = [
      press({ code: "KeyC", key: "c", shift: false }),
      press({ alt: true }),
      press({ control: false, shift: false }),
      press({ code: "ArrowRight", key: "ArrowRight" }),
    ].map((one) => keys.takes(one));
    said = [];
    keys.takes(CONTROL);
    await told();
    expect([others, keys.takes(press()), given]).toEqual([[false, false, false, false], false, []]);
  });

  it("leaves a key without Ctrl, Alt or Cmd where it is pressed", async () => {
    const { keys, given } = over(() => Promise.resolve(["+KeyA", "shift+KeyA", "ctrl+KeyA"]));
    keys.takes(CONTROL);
    await told();
    const a = press({ key: "a", code: "KeyA", control: false, shift: false });
    const taken = [a, { ...a, shift: true }, { ...a, control: true }].map((one) => keys.takes(one));
    expect([taken, given.length]).toEqual([[false, false, true], 1]);
  });

  it.each([
    ["no list", () => Promise.resolve({ length: 1 })],
    ["what is no text", () => Promise.resolve([1, null])],
    ["nothing, as it is gone", () => Promise.reject(new Error("gone"))],
  ])("takes no press where the page answers %s", async (_, said) => {
    const { keys } = over(said);
    keys.takes(CONTROL);
    await told();
    expect(keys.takes(press())).toBe(false);
  });

  it("writes what a key types as text alone, whatever it holds", async () => {
    const { keys, given } = over(() => Promise.resolve(["ctrl+shift+BracketLeft"]));
    keys.takes(CONTROL);
    await told();
    keys.takes(press({ key: '"}));alert(1)//' }));
    expect(given[0]).toContain(String.raw`{"key":"\"}));alert(1)//"`);
  });
});
