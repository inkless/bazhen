import { expect, it } from "vitest";
import { isButtonOrMove, isDeliberate } from "./deliberate.ts";

it.each([
  ["a letter", "a"],
  ["an arrow key", "\x1b[A"],
  ["a paste", "\x1b[200~ls\x1b[201~"],
  ["a button pressed", "\x1b[<0;3;4M"],
  ["a button pressed with Ctrl held", "\x1b[<16;3;4M"],
  ["a button pressed, as X10 reports it", "\x1b[M #$"],
])("takes the lease for %s", (_, data) => {
  expect(isDeliberate(data)).toBe(true);
});

it.each([
  ["focus coming", "\x1b[I"],
  ["focus going", "\x1b[O"],
  ["a button released", "\x1b[<0;3;4m"],
  ["a button released, as X10 reports it", "\x1b[M##$"],
  ["the pointer moving", "\x1b[<35;3;4M"],
  ["the pointer dragging", "\x1b[<32;3;4M"],
  ["the wheel", "\x1b[<64;3;4M"],
  ["the wheel, as X10 reports it", "\x1b[M`#$"],
])("doesn't take the lease for %s", (_, data) => {
  expect(isDeliberate(data)).toBe(false);
});

it.each([
  ["a button pressed", "\x1b[<0;3;4M", true],
  ["a button released", "\x1b[<0;3;4m", true],
  ["the pointer dragging", "\x1b[<32;3;4M", true],
  ["the pointer moving", "\x1b[<35;3;4M", true],
  ["a button released, as X10 reports it", "\x1b[M##$", true],
  ["the wheel", "\x1b[<64;3;4M", false],
  ["the wheel, as X10 reports it", "\x1b[M`#$", false],
  ["focus coming", "\x1b[I", false],
  ["a letter", "a", false],
  ["a paste with a report in it", "\x1b[200~\x1b[<0;3;4M\x1b[201~", false],
])("tells %s from a button or a move of the pointer", (_, data, is) => {
  expect(isButtonOrMove(data)).toBe(is);
});
