// @vitest-environment happy-dom
import { afterEach, expect, it } from "vitest";
import { clear, draw } from "../page.fixture.ts";
import { FileCounts } from "./FileCounts.tsx";

afterEach(clear);

it.each([
  [1234, 5, "+1,234 lines added −5 lines removed"],
  [3, 0, "+3 lines added"],
  [0, 2, "−2 lines removed"],
  [0, 0, ""],
])("says %i lines added and %i removed, and nothing of none", (added, removed, words) => {
  expect(draw(FileCounts, { added, removed }).box.textContent.trim()).toBe(words);
});
