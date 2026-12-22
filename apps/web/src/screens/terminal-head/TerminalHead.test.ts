// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";
import { clear, draw } from "../agent/page.fixture.ts";
import { TerminalHead } from "./TerminalHead.tsx";

afterEach(clear);

describe("TerminalHead", () => {
  it("labels its heading with the name it shows, then the word its lamp says", () => {
    const props = { lamp: "working", word: "working", name: "lark-3", subtitle: "Shell" } as const;
    const heading = draw(TerminalHead, props).box.querySelector("h1");
    const label = heading?.getAttribute("aria-label");
    expect([label, heading?.textContent]).toEqual(["lark-3, working", "lark-3"]);
    expect(label?.startsWith(String(heading?.textContent))).toBe(true);
  });
});
