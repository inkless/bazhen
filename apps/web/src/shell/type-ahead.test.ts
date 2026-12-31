// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { type Typed, takeTyped } from "../terminal/typed-early.ts";
import { draw, isIn, key, point, told } from "./drawn-terminal.fixture.ts";
import {
  focusShell,
  focusTerminal,
  followPresses,
  pressesNow,
  typeForShell,
} from "./terminal-focus.ts";

let stop = () => {};
beforeEach(() => {
  stop = followPresses();
});
afterEach(() => {
  stop();
  document.body.replaceChildren();
  window.history.replaceState(null, "", "/");
});

/** Draws the terminal `id`, and gives what is typed for it before it has focus. */
function drawShell(id: string) {
  const input = draw(id);
  const got: Typed[] = [];
  takeTyped(input, (typed) => void got.push(...typed.end().all));
  return { input, got: () => got.map(({ text }) => text).join("") };
}

/** An agent's terminal with focus, and every event of typing that reaches it. */
function agentsTerminal() {
  const input = draw("agents");
  const reached: string[] = [];
  for (const type of ["keydown", "keypress", "beforeinput", "input", "compositionend", "paste"]) {
    input.addEventListener(type, (event) => {
      // Alone it types nothing.
      if (!(event instanceof KeyboardEvent && event.key === "Shift")) reached.push(type);
    });
  }
  input.focus();
  return { input, reached };
}

const press = (input: HTMLElement, name: string, more: KeyboardEventInit = {}) =>
  input.dispatchEvent(key("keydown", name, { key: name, ...more }));

/** Types `text` at `input`, a key a letter. */
const typeAt = (input: HTMLElement, text: string) => {
  for (const letter of text) press(input, letter);
};

describe("typeForShell", () => {
  it("keeps every key from the terminal that has focus, and gives them to the shell once it has it", async () => {
    const agent = agentsTerminal();
    const since = pressesNow();
    const typed = typeForShell();
    typeAt(agent.input, "ls ");
    press(agent.input, "Shift");
    press(agent.input, "A", { shiftKey: true });
    for (const name of ["Backspace", "Tab", "Enter"]) press(agent.input, name);
    press(agent.input, "r", { ctrlKey: true });
    for (const type of ["keypress", "input"]) {
      agent.input.dispatchEvent(new Event(type, { bubbles: true, cancelable: true }));
    }
    typed.for("new");
    focusShell("new", { since });
    typeAt(agent.input, "x");
    const shell = drawShell("new");
    await told();
    expect([agent.reached, isIn(shell.input), shell.got()]).toEqual([
      [],
      true,
      "ls A\x7f\t\r\x12x",
    ]);
  });

  it("keeps a paste, and lets its key through to the browser", async () => {
    const agent = agentsTerminal();
    const since = pressesNow();
    const typed = typeForShell();
    const chord = key("keydown", "KeyV", { key: "V", ctrlKey: true, shiftKey: true });
    agent.input.dispatchEvent(chord);
    const clipboardData = new DataTransfer();
    clipboardData.setData("text/plain", "make");
    agent.input.dispatchEvent(new ClipboardEvent("paste", { clipboardData, bubbles: true }));
    typed.for("new");
    focusShell("new", { since });
    const shell = drawShell("new");
    await told();
    expect([agent.reached, chord.defaultPrevented, shell.got()]).toEqual([
      ["keydown"],
      false,
      "make",
    ]);
  });

  it("keeps a link copied without a text", async () => {
    const agent = agentsTerminal();
    const since = pressesNow();
    const typed = typeForShell();
    const clipboardData = new DataTransfer();
    clipboardData.setData("text/uri-list", "https://example.com/1");
    agent.input.dispatchEvent(new ClipboardEvent("paste", { clipboardData, bubbles: true }));
    typed.for("new");
    focusShell("new", { since });
    const shell = drawShell("new");
    await told();
    expect([agent.reached, shell.got()]).toEqual([[], "https://example.com/1"]);
  });

  it("gives nothing to another shell, though it takes the first one's place", async () => {
    const agent = agentsTerminal();
    typeForShell().for("first");
    typeAt(agent.input, "one");
    const second = typeForShell();
    second.for("second");
    typeAt(agent.input, "two");
    focusShell("second", { since: pressesNow() });
    const shell = drawShell("second");
    await told();

    typeForShell().for("third");
    typeAt(shell.input, "three");
    shell.input.blur();
    focusTerminal(() => shell.input);
    expect([agent.reached, shell.got()]).toEqual([[], "two"]);
  });

  it("gives keys back to what has focus once the shell didn't open, and drops what was kept", async () => {
    const agent = agentsTerminal();
    const typed = typeForShell();
    typeAt(agent.input, "ls");
    typed.stop();
    typeAt(agent.input, "y");
    focusShell("other", { since: pressesNow() });
    const other = drawShell("other");
    await told();
    expect([agent.reached, other.got()]).toEqual([["keydown"], ""]);
  });

  it.each([
    ["a click elsewhere", () => point("mouse")],
    ["Escape", () => press(document.body, "Escape")],
    ["a key of the app's", () => press(document.body, "K", { ctrlKey: true, shiftKey: true })],
  ])("gives up both the keys and focus on %s", async (_, act) => {
    const since = pressesNow();
    const typed = typeForShell();
    typeAt(document.body, "ls");
    act();
    typed.for("new");
    focusShell("new", { since });
    const shell = drawShell("new");
    await told();
    expect([isIn(shell.input), shell.got()]).toEqual([false, ""]);
  });

  it("drops what it kept when an input method takes a key, and gives focus all the same", async () => {
    const agent = agentsTerminal();
    const since = pressesNow();
    const typed = typeForShell();
    typeAt(agent.input, "l");
    press(agent.input, "Dead");
    typeAt(agent.input, "s");
    typed.for("new");
    focusShell("new", { since });
    const shell = drawShell("new");
    await told();
    expect([agent.reached, isIn(shell.input), shell.got()]).toEqual([[], true, ""]);
  });

  it("keeps no repeat of the key that asked for the shell", async () => {
    const agent = agentsTerminal();
    press(agent.input, "t");
    const since = pressesNow();
    const typed = typeForShell();
    press(agent.input, "t", { repeat: true });
    press(agent.input, "t");
    typed.for("new");
    focusShell("new", { since });
    const shell = drawShell("new");
    await told();
    expect([agent.reached, shell.got()]).toEqual([["keydown"], "t"]);
  });

  it("keeps nothing for a shell shown without its terminal", async () => {
    const well = document.body.appendChild(document.createElement("section"));
    well.className = "shell-well";
    well.dataset["shellId"] = "lost";
    focusShell("lost");
    const enter = key("keydown", "Enter", { key: "Enter" });
    well.dispatchEvent(enter);
    expect(enter.defaultPrevented).toBe(false);
  });
});
