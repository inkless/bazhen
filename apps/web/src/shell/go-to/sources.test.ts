import { describe, expect, it } from "vitest";
import type { PaletteGroup } from "@bazhen/web-ui/CommandPalette.tsx";
import type { PaletteScope } from "@bazhen/web-ui/palette-scope.ts";
import { folderOf, NOW, taskFolder } from "../../subjects/notebook.fixture.ts";
import { byAge } from "../../subjects/notebook.ts";
import { goToAgent, goToProject, goToShell, goToSources, goToTask } from "./go-to.fixture.ts";
import { APP_KEY_TABLE } from "../keys/table.ts";
import { GO_TO_SCOPES, goToResults, targetOf } from "./sources.ts";

const scope = (key: string): PaletteScope | undefined => GO_TO_SCOPES.find((s) => s.key === key);

/** Each group's id and its rows' labels. */
const shown = (groups: readonly PaletteGroup[]) =>
  groups.map((g) => [g.id, g.items.map((item) => item.label)]);

/** Each row's label and detail, across every group. */
const details = (groups: readonly PaletteGroup[]) =>
  groups.flatMap((g) => g.items.map((item) => [item.label, item.detail]));

/** Two tasks with pictures of the same names, the second's older. */
const FILED = [
  taskFolder("larkspur", "LK-207", "Which device", { "pictures/index.html": 5, "plan.md": 1 }),
  taskFolder("larkspur", "LK-214", "Keep both", {
    "pictures/index.html": 60,
    "pictures/one.png": 30,
    "plan.md": 90,
  }),
];

/** What Go to shows for `query` over the two tasks' files. */
const placed = (query: string) =>
  goToResults(goToSources({ files: byAge(FILED, NOW) }), query, undefined);
const filesFor = (query: string) =>
  placed(query)
    .find(({ id }) => id === "files")
    ?.items.map(({ id }) => id.slice("file:".length));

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
      ["files", []],
      ["actions", []],
    ]);
  });

  it("finds a file by a part of its name, five among other finds and thirty in its own scope", () => {
    const files = Array.from({ length: 40 }, (_, n) => ({
      place: `projects/lark/plans/Plan ${n}.md`,
      path: `Plan ${n}.md`,
      folder: "plans · lark",
      task: null,
    }));
    const sources = goToSources({
      files: [{ place: "x/a.md", path: "a.md", folder: "plan", task: null }, ...files],
    });
    const only = GO_TO_SCOPES.find(({ char }) => char === "/");
    const among = goToResults(sources, "PLAN", undefined).find(({ id }) => id === "files")?.items;
    const [scoped] = goToResults(sources, "plan", only);
    const [last] = goToResults(sources, "plan 39", only);
    expect([among?.length, among?.[0]?.label, scoped?.items.length, last?.items]).toEqual([
      5,
      "Plan 0.md",
      30,
      [{ id: "file:projects/lark/plans/Plan 39.md", label: "Plan 39.md", detail: "plans · lark" }],
    ]);
    expect(targetOf("file:projects/lark/a: b.md", sources)).toEqual({
      kind: "route",
      route: { name: "notebook-file", path: "projects/lark/a: b.md" },
    });
  });

  it("finds a file by its place first, however much of the way there is typed", () => {
    const own = "projects/larkspur/tasks/LK-214/pictures/index.html";
    const typed = [
      "LK-214/pictures/index.html",
      "lk-214/Pictures/index.html",
      "tasks/LK-214/pictures/index.html",
      own,
      `~/.local/share/bazhen/notebook/${own}`,
      `/srv/notebook/${own}`,
      "LK-214 pictures/index.html",
      "index.html LK-214",
    ];
    for (const query of typed) {
      expect([query, filesFor(query)?.[0], placed(query)[0]?.id]).toEqual([query, own, "files"]);
    }
  });

  it("finds the files of a folder by its place or its task's number and a part of their names", () => {
    const pictures = ["one.png", "index.html"].map(
      (name) => `projects/larkspur/tasks/LK-214/pictures/${name}`,
    );
    expect(["LK-214/pictures", "LK-214/pic", "lk-214 pictures"].map(filesFor)).toEqual([
      pictures,
      pictures,
      pictures,
    ]);
    expect(filesFor("larkspur one.png")).toEqual([pictures[0]]);
    // The folder alone is its task's page to go to, and a part of a name isn't what is meant above all.
    expect([filesFor("LK-214"), filesFor("tasks/LK-214")]).toEqual([[], []]);
    expect(placed("lk-214 pictures")[0]?.id).toBe("projects");
  });

  it("finds a file by the starts of its folders' and its own names, dashes and case aside", () => {
    const own = "projects/larkspur/tasks/LK-214/pictures/index.html";
    const typed = [
      "LK214/pic/index.html",
      "lk214/pic/ind",
      "tasks/lk_214/pictures/index",
      "lark/ta/LK214/p/indexhtml",
      "LK214 pictures/index.html",
    ];
    expect(typed.map((query) => filesFor(query)?.[0])).toEqual(typed.map(() => own));
    expect(["pic/ind", "/index_html"].map(filesFor)).toEqual(
      Array.from({ length: 2 }, () => ["projects/larkspur/tasks/LK-207/pictures/index.html", own]),
    );
    expect(placed("pictures/index")[0]?.id).toBe("files");
    // None is left out in the middle, and no letters are looked for within a name.
    expect(["LK214/index.html", "K214/pic/ind", "LK214/tures/ind"].map(filesFor)).toEqual([
      [],
      [],
      [],
    ]);
  });

  it("puts a place typed whole before one still typed, and that before shortened ones", () => {
    const files = byAge(
      [
        taskFolder("larkspur", "LK-1291", "Any", { "pic/a.png": 1, "pictures/a.png": 2 }),
        taskFolder("larkspur", "LK-129", "Any", {
          "pic/a.png": 9,
          "pic/a.png.txt": 8,
          "pictures/a.png": 7,
        }),
        taskFolder("larkspur", "LK-1290", "Any", { "pic/a.png": 3 }),
      ],
      NOW,
    );
    const found = goToResults(goToSources({ files }), "LK129/pic/a.png", scope("files"));
    const places = found[0]?.items.map(({ id }) => id.split("/tasks/")[1]);
    expect(places).toEqual([
      "LK-129/pic/a.png",
      "LK-129/pic/a.png.txt",
      "LK-129/pictures/a.png",
      "LK-1291/pic/a.png",
      "LK-1291/pictures/a.png",
      "LK-1290/pic/a.png",
    ]);
  });

  it("keeps the files found by their own path in their order, before those found by their place", () => {
    expect([filesFor("pictures/index.html"), filesFor("/index.html")]).toEqual(
      Array.from({ length: 2 }, () => [
        "projects/larkspur/tasks/LK-207/pictures/index.html",
        "projects/larkspur/tasks/LK-214/pictures/index.html",
      ]),
    );
    const files = byAge(
      [
        folderOf("larkspur", "plans", { "a.md": 1 }),
        folderOf("larkspur", "", { "old/plans/a.md": 9 }),
      ],
      NOW,
    );
    const both = goToResults(goToSources({ files }), "plans/a", scope("files"));
    expect(details(both)).toEqual([
      ["old/plans/a.md", "larkspur"],
      ["a.md", "plans · larkspur"],
    ]);
  });

  it("finds a file on the disk in its project alone, where one outside has the same place below it", () => {
    const files = byAge(
      [folderOf(null, "notes", { "a.md": 1 }), folderOf("larkspur", "tasks/notes", { "a.md": 2 })],
      NOW,
    );
    const query = "/srv/notebook/projects/larkspur/tasks/notes/a.md";
    expect(details(goToResults(goToSources({ files }), query, scope("files")))).toEqual([
      ["a.md", "tasks/notes · larkspur"],
    ]);
  });

  it("finds an agent by its project or its headline, and an action by its label", () => {
    const sources = goToSources();
    expect([
      shown(goToResults(sources, "fern", undefined))[1],
      shown(goToResults(sources, "second round", undefined))[1],
      shown(goToResults(sources, "details", undefined)).at(-1),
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
