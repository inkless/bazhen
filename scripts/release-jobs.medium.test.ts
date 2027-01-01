import { readFileSync } from "node:fs";
import { expect, it } from "vitest";
import { writers } from "./release-jobs.ts";

const workflow = readFileSync(new URL("../.github/workflows/release.yml", import.meta.url), "utf8");

it("makes a draft and a release of a version alone, never of a trial's tag", () => {
  expect(writers(workflow)).toEqual([
    ["drafted:", true],
    ["published:", true],
  ]);
});

it("sees a job that any tag would let publish", () => {
  const loose = workflow.replaceAll(" && !startsWith(github.ref_name, 'vet-')\n", "\n");
  expect(writers(loose)).toEqual([
    ["drafted:", false],
    ["published:", false],
  ]);
});
