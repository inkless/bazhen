import { describe, expect, it } from "vitest";
import { leastTerminal } from "./right-panel.tsx";

describe("leastTerminal", () => {
  it("is 60 columns of the terminal's own text, and its edge on both sides", () => {
    expect([12, 14, 20].map(leastTerminal)).toEqual([448, 520, 736]);
  });
});
