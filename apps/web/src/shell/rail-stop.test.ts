// @vitest-environment happy-dom
import { expect, it } from "vitest";
import { RAIL_STOP, railStopIn } from "./rail-stop.ts";

it("finds the control a list marked, and none where no list marked one", () => {
  const region = document.createElement("nav");
  const none = railStopIn(region);
  const marked = document.createElement("button");
  for (const [name, value] of Object.entries(RAIL_STOP)) marked.setAttribute(name, value);
  region.append(document.createElement("a"), marked);
  expect([none, railStopIn(region)]).toEqual([null, marked]);
});
