// Vitest setupFiles: seeds fast-check before each test file runs, and ends after each test what the
// web's fake terminal streams left running.

import * as fc from "fast-check";
import { afterEach } from "vitest";

import { fastCheckSeed } from "./fast-check-seed.ts";

fc.configureGlobal({ seed: fastCheckSeed(process.env) });

// The first `afterEach` there is, so it runs last, once the test's own has unmounted its page. Only
// a file that loaded apps/web/src/terminal/terminal.fixture.ts has `storyEnds`.
afterEach(() => {
  const end: unknown = Reflect.get(globalThis, "storyEnds");
  if (typeof end === "function") Reflect.apply(end, undefined, []);
});
