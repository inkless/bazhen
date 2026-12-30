import { expect, it } from "vitest";
import { newsOf } from "./release-notes.ts";

it("takes the first list alone, each item in one line", () => {
  const notes =
    "# 0.3.0\n\nIt is here.\n\n- Update Bazhen with\n  one press.\n- Agents start twice as fast.\n\n## More\n\n- `x`\n";
  expect(newsOf(notes)).toEqual(["Update Bazhen with one press.", "Agents start twice as fast."]);
  expect(newsOf("- One.")).toEqual(["One."]);
});

it("stops where there is no list, or a line that would show its marks", () => {
  expect(() => newsOf("# 0.3.0\n\nIt is here.\n")).toThrow("no list of what is new");
  for (const line of [
    "Run `bazhen`",
    "**New**",
    "[Docs](https://bazhen.dev)",
    "A <b>new</b> look",
  ]) {
    expect(() => newsOf(`- Fine.\n- ${line}\n`)).toThrow(`has to be plain text: ${line}`);
  }
});
