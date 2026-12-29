import { expect, it } from "vitest";
import { pictureOf } from "./picture.ts";
import { isPlain } from "./plain.ts";

const drawn = (words: string) =>
  `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50" width="100%" style="max-width:100px"><rect width="7"/><text>${words}</text></svg>`;

it("holds a chart in both schemes, each at its size on its own ground, and shows the one of its place", () => {
  const { svg, width, height } = pictureOf(
    { light: drawn("day"), dark: drawn("night"), width: 100, height: 50 },
    { light: "#ffffff", dark: "#000000" },
  );
  expect([width, height]).toEqual([124, 74]);
  expect(svg).toBe(
    '<svg xmlns="http://www.w3.org/2000/svg" width="124" height="74" viewBox="0 0 124 74">' +
      "<style>.dark{display:none}@media(prefers-color-scheme:dark){.dark{display:inline}.light{display:none}}</style>" +
      '<g class="light"><rect x="-9" y="-9" width="142" height="92" fill="#ffffff"/>' +
      '<svg x="12" y="12" width="100" height="50" xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50"><rect width="7"/><text>day</text></svg></g>' +
      '<g class="dark"><rect x="-9" y="-9" width="142" height="92" fill="#000000"/>' +
      '<svg x="12" y="12" width="100" height="50" xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50"><rect width="7"/><text>night</text></svg></g></svg>',
  );
});

it("writes a first tag anew, so that no two values the check has read become another", () => {
  const xmlns = 'xmlns="http://www.w3.org/2000/svg"';
  const halves = `<svg ${xmlns} fill="ur x=" height="l(//e.example#a)" class="a > b"></svg>`;
  const { svg } = pictureOf(
    { light: halves, dark: halves, width: 9, height: 9 },
    { light: "#ffffff", dark: "#000000" },
  );
  expect(isPlain(halves)).toBe(true);
  const tag = `<svg x="12" y="12" width="9" height="9" ${xmlns} fill="ur x=" class="a > b"></svg>`;
  expect(svg.split(tag)).toHaveLength(3);
  expect(svg).not.toContain("e.example");
});
