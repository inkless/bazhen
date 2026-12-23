import { parseJson } from "@bazhen/protocol/web";
import { assert, dictionary, nat, option, property, string } from "fast-check";
import { expect, it } from "vitest";
import { misplaced } from "./key-json.ts";

it.each([
  ["", "line 1 needs a { to start with"],
  ["[]", "line 1 needs a { to start with"],
  ["{\n  ctrl+j: 1\n}", "line 2 needs a key in double quotes"],
  ['{\n  "a": "x",\n}\n', "line 3 needs a key in double quotes"],
  ['{\n  "a" "x"\n}', "line 2 needs a colon after its key"],
  ['{\n  "a": secret\n}', "line 2 needs text in double quotes, or null, after its colon"],
  ['{"a": {"b": 1}}', "line 1 needs text in double quotes, or null, after its colon"],
  ['{\n  "a": "x"\n  "b": "y"\n}', "line 3 needs a comma or a } before what comes next"],
  ['{\n  "a": "x"\n\n', "line 2 needs a comma or a } before what comes next"],
  ['{\n  "a": "secret\n}', "line 2 has a quote that isn't closed"],
  [String.raw`{"a": "\x1b"}`, String.raw`line 1 has a \ that JSON doesn't know (Esc is \u001b)`],
  [
    '{"a": "x\ty"}',
    String.raw`line 1 has a tab or a control character in quotes, where JSON wants \t or \u001b`,
  ],
  ['{"a": "x"}\n}', "line 2 has more after the last }"],
  ['{"a": "x", "b": null, "c": 1}', null],
])("says which line of %j isn't JSON and what it needs, never repeating it", (text, wrong) => {
  expect(misplaced(text)).toBe(wrong);
});

it("finds something wrong exactly where the browser does", () => {
  const maps = dictionary(string(), option(string()));
  assert(
    property(maps, nat(), string({ maxLength: 2 }), (map, at, typed) => {
      const text = JSON.stringify(map, null, 2);
      // After its {, as this wants an object and the browser takes any JSON.
      const cut = 1 + (at % (text.length - 1));
      const edited = text.slice(0, cut) + typed + text.slice(cut + 1);
      const isJson = parseJson(edited) !== undefined;
      expect([misplaced(text), misplaced(edited) === null]).toEqual([null, isJson]);
    }),
    { numRuns: 2_000 },
  );
});
