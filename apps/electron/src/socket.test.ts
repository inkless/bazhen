import { describe, expect, it } from "vitest";
import { socketPath } from "./socket.ts";

const place = { platform: "linux", runtimeDir: "/run/user/7", tmp: "/var/t", uid: 7 } as const;

describe("socketPath", () => {
  it("is the command line's default on Linux, with a runtime folder and without", () => {
    expect([
      socketPath(place),
      socketPath({ ...place, runtimeDir: undefined }),
      socketPath({ ...place, runtimeDir: "run" }),
    ]).toEqual([
      "/run/user/7/bazhen/bazhen.sock",
      "/tmp/bazhen-7/bazhen.sock",
      "/tmp/bazhen-7/bazhen.sock",
    ]);
  });

  it("is in the person's temporary folder on a Mac, whatever else is set", () => {
    expect(socketPath({ ...place, platform: "darwin" })).toBe("/var/t/bazhen/bazhen.sock");
  });
});
