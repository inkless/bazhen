// The desktop app imports nothing of the protocol, so it writes the version it speaks itself. Here it
// is held to the one the daemon and `bazhen remote app` speak, as `make schema` publishes it.
import { expect, it } from "vitest";
import { VERSION } from "../apps/electron/src/version.ts";
import { REMOTE_VERSION } from "../packages/protocol/src/gen/constants.ts";

it("the desktop app speaks the version Bazhen does", () => {
  expect(VERSION).toBe(REMOTE_VERSION);
});
