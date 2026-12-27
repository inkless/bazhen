import { describe, expect, it } from "vitest";
import { projectsOf } from "./folders.ts";

/** The names of the projects that may be picked, null for no project. */
const offered = (...given: Parameters<typeof projectsOf>) =>
  projectsOf(...given).map((one) => (one === "none" ? null : one.project));

describe("the projects to pick from", () => {
  it("are the app's in its order, then by name those only something written is in", () => {
    const seen = ["quince", "gone", null, "early", "gone"];
    expect(offered([null, "larkspur", "quince"], seen, "all")).toEqual([
      null,
      "larkspur",
      "quince",
      "early",
      "gone",
    ]);
  });

  it("end in no project where the app doesn't place it", () => {
    expect(offered(["quince"], ["early"], "all")).toEqual(["quince", "early", null]);
    expect(offered([], [], "none")).toEqual([null]);
  });

  it("keep the one picked, though nothing in it was seen", () => {
    expect(offered(["quince"], [], { project: "larkspur" })).toEqual(["quince", "larkspur", null]);
  });
});
