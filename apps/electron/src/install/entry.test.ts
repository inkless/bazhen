import { describe, expect, it } from "vitest";
import { launcherEntry } from "./entry.ts";

const execOf = (program: string) => /^Exec=(.*)$/m.exec(launcherEntry(program))?.[1];

describe("launcherEntry", () => {
  it("starts the program at its path, whatever the path holds", () => {
    expect(["/home/ada/bazhen", "/home/a b/50%", String.raw`/home/$a"\b`].map(execOf)).toEqual([
      '"/home/ada/bazhen"',
      '"/home/a b/50%%"',
      String.raw`"/home/\\$a\\"\\\\b"`,
    ]);
  });
});
