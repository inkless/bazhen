import { describe, expect, it } from "vitest";
import { pathsIn } from "./notebook-paths.ts";

const NOTEBOOK = "/home/dev/my notebook";

/** What each path in `text` leads to, and what of the text it is. */
const found = (text: string, folder = NOTEBOOK) =>
  pathsIn(text, folder).map(({ at, length, to }) => [
    text.slice(at, at + length),
    "route" in to ? to.route : null,
  ]);

describe("the whole paths in the notebook that a text has in it", () => {
  it("lead to a file, or to a folder by the slash at its end, without what a sentence puts around them", () => {
    const [file, folder] = [`${NOTEBOOK}/a/é.md`, `${NOTEBOOK}/a/b/`];
    expect(found(`${file}:12:3, (${file}) "${folder}". ${file}!`)).toEqual([
      [file, { name: "notebook-file", path: "a/é.md" }],
      [file, { name: "notebook-file", path: "a/é.md" }],
      [folder, { name: "notebook-folder", path: "a/b" }],
      [file, { name: "notebook-file", path: "a/é.md" }],
    ]);
  });

  it("are the same where the notebook's folder is said with a slash at its end", () => {
    const file = `${NOTEBOOK}/plan.md`;
    expect(found(file, `${NOTEBOOK}/`)).toEqual([
      [file, { name: "notebook-file", path: "plan.md" }],
    ]);
  });

  it.each([
    ["of another folder", "/home/dev/other/plan.md"],
    ["that only starts like it", `${NOTEBOOK}-old/plan.md`],
    ["that goes on from another path", `/mnt${NOTEBOOK}/plan.md`],
    ["that climbs out of it", `${NOTEBOOK}/../plan.md`],
    ["that may be a folder or a file", `${NOTEBOOK}/projects/lark`],
    ["of the folder alone", `${NOTEBOOK}/`],
  ])("are none %s", (_, path) => {
    expect(found(`See ${path} now.`)).toEqual([]);
  });
});
