// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";
import { listedLauncher } from "./agent.fixture.ts";
import { FirstStart, isFirstStart } from "./LauncherWords.tsx";
import { clear, draw } from "./page.fixture.ts";

afterEach(clear);

describe("isFirstStart", () => {
  it("is so for a launcher new or changed since, and not for one started, unusable or absent", () => {
    const launchers = [
      listedLauncher({ started: "no" }),
      listedLauncher({ started: "changed" }),
      listedLauncher({ started: "yes" }),
      listedLauncher({ problem: "its program is gone" }),
      null,
    ];
    expect(launchers.map(isFirstStart)).toEqual([true, true, false, false, false]);
  });
});

describe("FirstStart", () => {
  it("shows the command as it is typed, whether it is new or has changed", () => {
    const shown = (["no", "changed"] as const).map((started) => {
      const launcher = listedLauncher({ command: ["wrapper", "--as", "me"], started });
      const { box } = draw(FirstStart, { launcher, action: "Respawn" });
      return box.querySelector("code")?.textContent;
    });
    expect(shown).toEqual(["wrapper --as me", "wrapper --as me"]);
  });

  it("shows what connecting would run as well, as a start allows both", () => {
    const launcher = listedLauncher({ command: ["where"], connect: ["up", "--wait"] });
    const said = (["no", "changed"] as const).map((started) => {
      const props = { launcher: { ...launcher, started }, action: "Look" };
      return draw(FirstStart, props).box.textContent;
    });
    expect(said).toEqual([
      "Look runs where. Connect, when you press it, runs up --wait.",
      "The launcher claude-gateway has changed since you last started it. Look now runs where. Connect, when you press it, runs up --wait.",
    ]);
  });

  it("shows no two commands alike", () => {
    const shown = [
      ["env", "A=1", "~/bin/wrapper", "--flag", "x", "claude"],
      ["env", "A=1", "/bin/wrapper", "--flag x", "claude"],
      ["sh", "-c", "it's  $HOME", ""],
    ].map((command) => {
      const launcher = listedLauncher({ command });
      return draw(FirstStart, { launcher, action: "Respawn" }).box.querySelector("code")
        ?.textContent;
    });
    expect(shown).toEqual([
      "env A=1 '~/bin/wrapper' --flag x claude",
      "env A=1 /bin/wrapper '--flag x' claude",
      String.raw`sh -c 'it'\''s  $HOME' ''`,
    ]);
  });
});
