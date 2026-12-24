import { afterEach, expect, it, vi } from "vitest";
import { defaultFontSize } from "./font-size.ts";

afterEach(() => vi.unstubAllGlobals());

it.each([
  ["a computer", "(pointer: fine)", 14],
  ["a touch device", "(pointer: coarse)", 12],
])("draws a terminal's text by default at the size for %s", (_, pointer, size) => {
  vi.stubGlobal("matchMedia", (query: string) => ({ matches: query === pointer }));
  expect(defaultFontSize()).toBe(size);
});
