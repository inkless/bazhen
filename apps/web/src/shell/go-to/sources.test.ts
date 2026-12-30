import { describe, expect, it } from "vitest";
import type { PaletteGroup } from "@bazhen/web-ui/CommandPalette.tsx";
import type { PaletteScope } from "@bazhen/web-ui/palette-scope.ts";
import { namedFile, namedFolder, namedTask } from "../../subjects/search.fixture.ts";
import type { SearchName } from "../../subjects/search.ts";
import { goToAgent, goToProject, goToShell, goToSources, goToTask } from "./go-to.fixture.ts";
import { APP_KEY_TABLE } from "../keys/table.ts";
import { GO_TO_SCOPES, goToResults, namesSought, targetOf } from "./sources.ts";

const scope = (key: string | undefined): PaletteScope | undefined =>
  GO_TO_SCOPES.find((s) => s.key === key);

/** Each group's id and its rows' labels. */
const shown = (groups: readonly PaletteGroup[]) =>
  groups.map((g) => [g.id, g.items.map((item) => item.label)]);

/** Each row's label and detail, across every group. */
const details = (groups: readonly PaletteGroup[]) =>
  groups.flatMap((g) => g.items.map((item) => [item.label, item.detail]));

/** What the daemon found by its name for the words typed. */
const answered = (names: readonly SearchName[], hasFailed = false) => ({
  names: { path: "/v1/search", names, hasFailed },
});
const ALL = "All results for “mail”";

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
      ["agents", ["@lark-lead", "@lark-worker", "@fern-reviewer"]],
    ]);
  });

  it("has the two reloads last, found by typing, and neither with a key", () => {
    const every = goToSources({ actions: new Set(APP_KEY_TABLE.map(({ action }) => action)) });
    const [first] = goToResults(every, "", undefined);
    const [all] = goToResults(every, "", scope("actions"));
    const found = goToResults(every, "reload", undefined).find(({ id }) => id === "actions");
    const both = [
      { id: "action:page.reload", label: "Reload Page" },
      { id: "action:config.reload", label: "Reload config.toml" },
    ];
    expect([all?.items.slice(-2), found?.items]).toEqual([both, both]);
    expect(first?.items.map(({ label }) => label)).not.toContain("Reload Page");
  });

  it("lists projects, agents, shells, then actions holding what is typed, whatever its case", () => {
    const sources = goToSources({ projects: [goToProject("lark", 2), goToProject("fern", 1)] });
    expect(shown(goToResults(sources, "LARK", undefined))).toEqual([
      ["projects", ["lark"]],
      ["agents", ["@lark-lead", "@lark-worker"]],
      ["tasks", []],
      ["shells", ["lark · pnpm test"]],
      ["actions", []],
      ["names", []],
    ]);
  });

  it("puts below all else what the notebook has by its name, and last the way to all of it", () => {
    const names = [
      namedTask(3, "Sort the mail"),
      namedFolder("mail", "tasks/LK-9/pictures"),
      namedFile("mail.html", [9, "Draw the mailbox"], { alike: 1234 }),
    ];
    const sources = goToSources({ ...answered(names), agents: [goToAgent("mail-lead")] });
    const groups = goToResults(sources, " mail ", undefined);
    expect([groups[1]?.items[0]?.label, groups.map(({ isLate }) => isLate === true)]).toEqual([
      "@mail-lead",
      [false, false, false, false, false, true],
    ]);
    expect(groups.at(-1)?.items.map(({ kind, label, detail }) => [kind, label, detail])).toEqual([
      ["Task", "LK-3", "Sort the mail"],
      ["Folder", "mail", "larkspur › tasks › LK-9 › pictures"],
      ["File", "mail.html", "larkspur › LK-9 · Draw the mailbox · 1,234 more are called so"],
      ["Search", ALL, "In the Notebook, with what is written in files"],
    ]);
  });

  it("goes to each name's own page, and to the Notebook's search with the words typed", () => {
    const names = [
      namedTask(3, "Sort the mail"),
      namedFolder("a: b", "tasks/LK-9"),
      namedFile("a: b.md", [9, "Draw"]),
    ];
    const sources = goToSources(answered(names));
    const last = goToResults(sources, " a: b ", undefined).at(-1);
    expect(last?.items.map(({ id }) => targetOf(id, sources))).toEqual([
      { kind: "route", route: { name: "task", id: "LK-3" } },
      {
        kind: "route",
        route: { name: "notebook-folder", path: "projects/larkspur/tasks/LK-9/a: b" },
      },
      {
        kind: "route",
        route: { name: "notebook-file", path: "projects/larkspur/tasks/LK-9/a: b.md" },
      },
      { kind: "search", find: "a: b" },
    ]);
  });

  it("finds words typed together in what the app knows itself, below what has them as they stand", () => {
    const sources = goToSources({
      agents: [goToAgent("fern", { headline: null }), goToAgent("foo-bar-2", { headline: null })],
      projects: [goToProject("web-foo-bar", 0)],
      shells: [goToShell("term_a", { label: "foo bar · tests" })],
      tasks: [
        goToTask(1, { title: "Draw foo-bar" }),
        goToTask(2, { title: "Read a foobar" }),
        goToTask(3, { title: "Draw a fool's bar" }),
      ],
      ...answered([namedFile("foo-bar-notes.md", [9, "Draw"])]),
    });
    expect(shown(goToResults(sources, "foobar", undefined))).toEqual([
      ["projects", ["web-foo-bar"]],
      ["agents", ["@foo-bar-2"]],
      ["tasks", ["LK-2", "LK-1"]],
      ["shells", ["foo bar · tests"]],
      ["actions", []],
      ["names", ["foo-bar-notes.md", "All results for “foobar”"]],
    ]);
    const actions = goToResults(sources, "details orhide", scope("actions"));
    expect(shown(actions)).toEqual([["actions", ["Show or hide Details"]]]);
  });

  it("lists a task once, where the app has it as an open one", () => {
    const names = [namedTask(3, "Sort the mail"), namedTask(4, "Send the mail")];
    const sources = goToSources({
      ...answered(names),
      tasks: [goToTask(3, { title: "Sort the mail" })],
    });
    expect(shown(goToResults(sources, "mail", scope("tasks")))).toEqual([
      ["tasks", ["LK-3"]],
      ["names", ["LK-4"]],
    ]);
    expect(shown(goToResults(sources, "mail", undefined)).at(-1)).toEqual(["names", ["LK-4", ALL]]);
  });

  it("lists eight names among other finds and thirty in a scope", () => {
    const names = Array.from({ length: 40 }, (_, n) => namedFile(`mail-${n}.md`, [9, "Draw"]));
    const sources = goToSources(answered(names));
    const counts = [undefined, scope("files")].map(
      (only) => goToResults(sources, "mail", only).at(-1)?.items.length,
    );
    expect(counts).toEqual([9, 31]);
  });

  it("has the newest files in their scope with nothing typed, and no search for nothing", () => {
    const sources = goToSources(answered([namedFile("plan.md", [9, "Draw"])]));
    expect(shown(goToResults(sources, " ", scope("files")))).toEqual([["names", ["plan.md"]]]);
    expect(goToResults(sources, " ", undefined).map(({ id }) => id)).toEqual(["actions", "agents"]);
  });

  it("still leads to the Notebook's search where the names can't be read, and says so", () => {
    const last = goToResults(goToSources(answered([], true)), "mail", undefined).at(-1);
    expect(last?.items.map(({ label, detail }) => [label, detail])).toEqual([
      [ALL, "In the Notebook, as its names can't be read now"],
    ]);
  });

  it("finds an agent by its project or its headline, and an action by its label", () => {
    const sources = goToSources();
    expect([
      shown(goToResults(sources, "fern", undefined))[1],
      shown(goToResults(sources, "second round", undefined))[1],
      shown(goToResults(sources, "details", undefined)).at(-2),
    ]).toEqual([
      ["agents", ["@fern-reviewer"]],
      ["agents", ["@lark-lead"]],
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

  it("lists only the actions the app can do now, and never Go to itself, nor a close of the shell focus was in", () => {
    const sources = goToSources({ actions: new Set(["goto", "shell.close", "shortcuts"]) });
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
      ["@lark-lead", "lark · Reviewing the sync PR's second round"],
      ["@lark-worker", "lark · Writing the merge step's tests; two of five pass."],
      ["@fern-reviewer", "fern · Waiting on CI for the last push"],
    ]);
    expect(details(goToResults(goToSources(), "", scope("shells")))).toEqual([
      ["notes", "~/workspace/notes"],
      ["lark · pnpm test", "with @lark-worker"],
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

  it("finds a task by its short id in any case, or its title, the id typed in full first", () => {
    const tasks = [
      goToTask(214, { title: "Sync" }),
      goToTask(21, { title: "Trim" }),
      goToTask(7, { shortId: null, title: "Merge lk-21" }),
      goToTask(9, { title: "Ship" }),
    ];
    const found = (query: string) =>
      details(goToResults(goToSources({ tasks }), query, scope("tasks")));
    expect([found("lk-21"), found("SHIP")]).toEqual([
      [
        ["LK-21", "Trim"],
        ["LK-214", "Sync"],
        ["Merge lk-21", undefined],
      ],
      [["LK-9", "Ship"]],
    ]);
  });

  it("finds a task by its short id without the dash, the whole one first", () => {
    const tasks = [
      goToTask(214, { title: "Sync" }),
      goToTask(21, { title: "Trim" }),
      goToTask(9, { title: "Read lk21" }),
    ];
    const found = goToResults(goToSources({ tasks }), "lk21", undefined);
    expect([found[0]?.id, found[0]?.items.map(({ label }) => label)]).toEqual([
      "tasks",
      ["LK-21", "LK-9", "LK-214"],
    ]);
  });

  it("lists five tasks among other finds, thirty in their scope, and none while nothing is typed", () => {
    const sources = goToSources({ tasks: Array.from({ length: 40 }, (_, n) => goToTask(n + 1)) });
    const counts = [
      goToResults(sources, "task", undefined),
      goToResults(sources, "", scope("tasks")),
      goToResults(sources, "", undefined),
    ].map((groups) => groups.find((g) => g.id === "tasks")?.items.length);
    expect(counts).toEqual([5, 30, undefined]);
  });

  it("puts the task of the short id typed before everything, and the agent of that name after it", () => {
    const sources = goToSources({
      agents: [goToAgent("LK-214"), goToAgent("lark-rev"), goToAgent("LK-21")],
      tasks: [goToTask(214), goToTask(21)],
      projects: [goToProject("lk-21-tools", 1)],
    });
    expect(shown(goToResults(sources, "lk-21", undefined)).slice(0, 3)).toEqual([
      ["tasks", ["LK-21", "LK-214"]],
      ["projects", ["lk-21-tools"]],
      ["agents", ["@LK-21", "@LK-214"]],
    ]);
  });

  it("reads an agent out as one, in its own row and in its shell's", () => {
    const [agents] = goToResults(goToSources(), "lark-worker", scope("agents"));
    const [shells] = goToResults(goToSources(), "pnpm", scope("shells"));
    expect([agents, shells].map((group) => group?.items.map(({ said }) => said))).toEqual([
      [{ label: "agent lark-worker" }],
      [{ detail: "with agent lark-worker" }],
    ]);
  });

  it("puts the agent whose name is typed in full first, and none out of turn with nothing typed", () => {
    const nameless = goToAgent("a", { name: "", label: "lark (00000a)" });
    const sources = goToSources({ agents: [goToAgent("lark-10"), goToAgent("lark-1"), nameless] });
    expect(
      ["lark-1", " "].map((query) => shown(goToResults(sources, query, scope("agents")))),
    ).toEqual([
      [["agents", ["@lark-1", "@lark-10"]]],
      [["agents", ["@lark-10", "@lark-1", "lark (00000a)"]]],
    ]);
  });

  it("finds an agent by its name with its dash, spaces and case aside, and by its parts in any order", () => {
    const sources = goToSources({
      agents: ["LK-214", "mac-lead", "LK-lead"].map((id) => goToAgent(id)),
    });
    const found = (query: string) =>
      goToResults(sources, query, scope("agents"))[0]?.items.map(({ label }) => label);
    expect(["lk214", "lk 214", "LK_214", "maclead", "mac lead", "lead lk"].map(found)).toEqual([
      ["@LK-214"],
      ["@LK-214"],
      ["@LK-214"],
      ["@mac-lead"],
      ["@mac-lead"],
      ["@LK-lead"],
    ]);
  });

  it("puts the agent named so first, then names that begin so, other names, and what else has it", () => {
    const sources = goToSources({
      agents: [
        goToAgent("fern", { headline: { text: "Asks lk-21" } }),
        goToAgent("old-LK-21"),
        goToAgent("LK-214"),
        goToAgent("LK-21"),
        goToAgent("LK-210"),
      ],
    });
    const found = (query: string) => shown(goToResults(sources, query, scope("agents")));
    expect([found("lk-21"), found("lk21")]).toEqual([
      [["agents", ["@LK-21", "@LK-214", "@LK-210", "@old-LK-21", "@fern"]]],
      [["agents", ["@LK-21", "@LK-214", "@LK-210", "@old-LK-21"]]],
    ]);
  });

  it("finds projects and shells by their names in the same way, a shell's folder after", () => {
    const sources = goToSources({
      agents: [],
      projects: [goToProject("old-lark-web", 0), goToProject("lark-web", 0)],
      shells: [
        goToShell("term_a", { label: "notes", cwd: "/srv/lark web" }),
        goToShell("term_b", { label: "Lark_web" }),
      ],
    });
    const found = ["projects", "shells"].map((key) =>
      shown(goToResults(sources, "lark web", scope(key))),
    );
    expect(found).toEqual([
      [["projects", ["lark-web", "old-lark-web"]]],
      [["shells", ["Lark_web", "notes"]]],
    ]);
  });

  it("puts a task before the agent of its name however the name is typed, and shows both", () => {
    const sources = goToSources({
      agents: [goToAgent("LK-21")],
      tasks: [goToTask(21)],
      projects: [goToProject("lk-21-tools", 1)],
    });
    const found = (query: string) => shown(goToResults(sources, query, undefined)).slice(0, 3);
    const both = [
      ["tasks", ["LK-21"]],
      ["projects", ["lk-21-tools"]],
      ["agents", ["@LK-21"]],
    ];
    expect(["LK-21", "lk21", "lk 21"].map(found)).toEqual([both, both, both]);
  });

  it("gives an action its key", () => {
    const [actions] = goToResults(goToSources(), "shortcuts", scope("actions"));
    expect(actions?.items).toEqual([
      { id: "action:shortcuts", label: "Keyboard shortcuts", chord: "mod+/" },
    ]);
  });
});

describe("namesSought", () => {
  it("is of every name, or of the scope's alone, and of none where a scope has none", () => {
    const asked = [undefined, "tasks", "files", "agents"].map((key) =>
      namesSought("mail", scope(key)),
    );
    expect(asked).toEqual([
      { find: "mail", of: "names" },
      { find: "mail", of: "taskNames" },
      { find: "mail", of: "fileNames" },
      null,
    ]);
  });

  it("is of the newest files alone while nothing is typed", () => {
    const asked = [undefined, "tasks", "files"].map((key) => namesSought(" ", scope(key)));
    expect(asked).toEqual([null, null, { find: " ", of: "fileNames" }]);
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

  it("goes to a task's page by its short id, and by its long one where it has none", () => {
    const tasks = [goToTask(214), goToTask(7, { shortId: null })];
    const [group] = goToResults(goToSources({ tasks }), "", scope("tasks"));
    expect(group?.items.map(({ id }) => targetOf(id, goToSources()))).toEqual([
      { kind: "route", route: { name: "task", id: "LK-214" } },
      { kind: "route", route: { name: "task", id: "task_7" } },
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
