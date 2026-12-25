import { describe, expect, it } from "vitest";
import type { PaletteGroup } from "@bazhen/web-ui/CommandPalette.tsx";
import type { PaletteScope } from "@bazhen/web-ui/palette-scope.ts";
import { goToProject, goToShell, goToSources } from "./go-to.fixture.ts";
import { GO_TO_SCOPES, goToResults, targetOf } from "./sources.ts";

const scope = (key: string): PaletteScope | undefined => GO_TO_SCOPES.find((s) => s.key === key);

/** Each group's id and its rows' labels. */
const shown = (groups: readonly PaletteGroup[]) =>
  groups.map((g) => [g.id, g.items.map((item) => item.label)]);

/** Each row's label and detail, across every group. */
const details = (groups: readonly PaletteGroup[]) =>
  groups.flatMap((g) => g.items.map((item) => [item.label, item.detail]));

describe("goToResults", () => {
  it("offers the first actions, then the agents, while nothing is typed", () => {
    const sources = goToSources();
    expect(shown(goToResults(sources, " ", undefined))).toEqual([
      [
        "actions",
        [
          "Needs you",
          "Tasks",
          "Keyboard shortcuts",
          "Show or hide the fleet",
          "Show or hide Details",
        ],
      ],
      ["agents", ["lark-lead", "lark-worker", "fern-reviewer"]],
    ]);
  });

  it("lists projects, agents, shells, then actions holding what is typed, whatever its case", () => {
    const sources = goToSources({ projects: [goToProject("lark", 2), goToProject("fern", 1)] });
    expect(shown(goToResults(sources, "LARK", undefined))).toEqual([
      ["projects", ["lark"]],
      ["agents", ["lark-lead", "lark-worker"]],
      ["shells", ["lark · pnpm test"]],
      ["actions", []],
    ]);
  });

  it("finds an agent by its project or its headline, and an action by its label", () => {
    const sources = goToSources();
    expect([
      shown(goToResults(sources, "fern", undefined))[1],
      shown(goToResults(sources, "second round", undefined))[1],
      shown(goToResults(sources, "details", undefined))[3],
    ]).toEqual([
      ["agents", ["fern-reviewer"]],
      ["agents", ["lark-lead"]],
      ["actions", ["Show or hide Details"]],
    ]);
  });

  it("shows an action's first key as it is bound now, and none for one with no key", () => {
    const bindings = [
      { action: "shortcuts", chords: ["mod+j", "?"] },
      { action: "needs-you", chords: [] },
    ];
    const [actions] = goToResults(goToSources({ bindings }), "", scope("actions"));
    expect(
      ["shortcuts", "needs-you"].map(
        (action) => actions?.items.find((item) => item.id === `action:${action}`)?.chord,
      ),
    ).toEqual(["mod+j", undefined]);
  });

  it("lists only the actions the app can do now, and never Go to itself", () => {
    const sources = goToSources({ actions: new Set(["goto", "shortcuts"]) });
    expect(shown(goToResults(sources, "", scope("actions")))).toEqual([
      ["actions", ["Keyboard shortcuts"]],
    ]);
  });

  it("leaves out the keys that switch project, as it lists the projects themselves", () => {
    const sources = goToSources({ actions: new Set(["project.1", "shortcuts"]) });
    expect(shown(goToResults(sources, "", scope("actions")))).toEqual([
      ["actions", ["Keyboard shortcuts"]],
    ]);
  });

  it("lists every open shell in their scope, leaving out the lost and the closed", () => {
    const sources = goToSources({
      shells: [
        goToShell("term_a", { label: "a" }),
        goToShell("term_b", { label: "b", state: "lost" }),
        goToShell("term_c", { label: "c", state: "closed" }),
        goToShell("term_d", { label: "d", state: "exited" }),
      ],
    });
    expect(shown(goToResults(sources, "", scope("shells")))).toEqual([["shells", ["a", "d"]]]);
  });

  it("describes an agent by its project and headline, and a shell by its agent or its folder", () => {
    expect(details(goToResults(goToSources(), "", scope("agents")))).toEqual([
      ["lark-lead", "lark · Reviewing the sync PR's second round"],
      ["lark-worker", "lark · Writing the merge step's tests; two of five pass."],
      ["fern-reviewer", "fern · Waiting on CI for the last push"],
    ]);
    expect(details(goToResults(goToSources(), "", scope("shells")))).toEqual([
      ["notes", "~/workspace/notes"],
      ["lark · pnpm test", "with lark-worker"],
    ]);
  });

  it("says how many agents each project has in their scope, one with none too", () => {
    const sources = goToSources({
      projects: [goToProject("lark", 2), goToProject("fern", 1), goToProject("quill", 0)],
    });
    expect(details(goToResults(sources, "", scope("projects")))).toEqual([
      ["lark", "2 agents · active now"],
      ["fern", "1 agent · active now"],
      ["quill", "No agents"],
    ]);
  });

  it("lists no project while nothing is typed and no scope is chosen", () => {
    const sources = goToSources({ projects: [goToProject("lark", 2)] });
    expect(goToResults(sources, "", undefined).map((g) => g.id)).toEqual(["actions", "agents"]);
  });

  it("gives an action its key", () => {
    const [actions] = goToResults(goToSources(), "shortcuts", scope("actions"));
    expect(actions?.items).toEqual([
      { id: "action:shortcuts", label: "Keyboard shortcuts", chord: "mod+/" },
    ]);
  });
});

describe("targetOf", () => {
  it("goes to an agent's page, a standalone shell's, and an agent's shell's agent", () => {
    const sources = goToSources();
    expect([
      targetOf("agent:agent_lark-lead", sources),
      targetOf("shell:term_notes", sources),
      targetOf("shell:term_tests", sources),
    ]).toEqual([
      { kind: "route", route: { name: "agent", id: "agent_lark-lead" } },
      { kind: "route", route: { name: "shell", id: "term_notes" } },
      { kind: "shell", id: "term_tests", agentId: "agent_lark-worker" },
    ]);
  });

  it("switches to a project, and does nothing for one no longer there", () => {
    const sources = goToSources({ projects: [goToProject("lark", 2)] });
    expect([
      targetOf("project:project_lark", sources),
      targetOf("project:project_fern", sources),
    ]).toEqual([{ kind: "project", project: goToProject("lark", 2) }, undefined]);
  });

  it("does an action, and nothing for an id it never made or a shell now gone", () => {
    const sources = goToSources();
    expect([
      targetOf("action:fleet.toggle", sources),
      targetOf("action:launch", sources),
      targetOf("shell:term_gone", sources),
      targetOf("tab:1", sources),
    ]).toEqual([{ kind: "action", action: "fleet.toggle" }, undefined, undefined, undefined]);
  });
});
