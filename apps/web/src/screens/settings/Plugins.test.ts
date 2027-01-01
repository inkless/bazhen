// @vitest-environment happy-dom
import type { ViewBody } from "@bazhen/protocol/web";
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import {
  CONFIRMATION,
  confirmedPlugin,
  pluginChange,
  pluginOffer,
  pluginPart,
  pluginRow,
  pluginsBody,
} from "../../subjects/plugins.fixture.ts";
import { fakeSubjects } from "../../subjects/subjects.fixture.ts";
import { Plugins } from "./Plugins.tsx";
import { when } from "./words.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 0)));

/** No answer to an action, which may have done what it was asked. */
const lost = () => {
  const problem = { code: null, message: "couldn't reach the daemon", retryable: true };
  return Promise.reject(Object.assign(new Error(problem.message), { problem }));
};

/** The section over a daemon that serves `body`, and answers each action with `answer`. */
async function open(body: ViewBody, answer?: (path: string) => unknown) {
  const fake = fakeSubjects(answer, () => ({ body }));
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const plugins = createElement(Plugins, { isAsked: false });
  act(() => root.render(createElement(fake.Provide, null, plugins)));
  await settle();
  const serve = (now: ViewBody) => act(() => fake.view(1, now));
  return {
    serve,
    acted: () => fake.sent.flatMap((sent) => (sent.type === "act" ? [sent.path] : [])),
  };
}

const words = (selector: string) =>
  [...document.querySelectorAll(selector)].map((each) => each.textContent);
const names = () =>
  [...document.querySelectorAll("button")].map((b) => b.getAttribute("aria-label"));
const press = async (name: string) => {
  act(() => document.querySelector<HTMLElement>(`button[aria-label="${name}"]`)?.click());
  await settle();
};
const PATH = "/home/me/.config/bazhen/plugins/tickets";
const AT = "2026-12-28T09:00:00.000Z";

describe("the plugins in Settings", () => {
  it("says that there are none, and where to put one", async () => {
    await open(pluginsBody([]));
    expect([words("h2"), words("section > p").at(-1)]).toEqual([
      ["Plugins"],
      "There are no plugins. To add one, put its folder in plugins, beside config.toml, then press Reload.",
    ]);
  });

  it("doesn't say that there are none while something is wrong with the folder", async () => {
    await open(pluginsBody([], [], { problems: ["can't read plugins/: EACCES"] }));
    expect(words("section > p").slice(1)).toEqual(["can't read plugins/: EACCES."]);
  });

  it("shows a plugin's title, name, folder and where that leads, what it does and makes", async () => {
    const row = pluginRow({ leadsTo: "/srv/tickets", pages: ["a/x.html", "b/y.html"] });
    await open(pluginsBody([row]));
    expect([words("li h3"), words("li p")]).toEqual([
      ["Jira tickets"],
      [
        "Waiting for you. It doesn't run until you confirm it.",
        `tickets, in ${PATH}, which leads to /srv/tickets`,
        "Labels links: runs links.sh, for up to 60 seconds.",
        "Its pages: a/x.html, b/y.html",
      ],
    ]);
  });

  it("says where to write a page for one that has none, and nothing of it for another", async () => {
    const page = [pluginPart({ name: "page", run: "page.sh" })];
    await open(
      pluginsBody([
        pluginRow({ id: "status", parts: page }),
        pluginRow({ id: "made", parts: page, pages: ["a/x.html"] }),
        pluginRow({ id: "links" }),
      ]),
    );
    const said = words("li p").filter((text) => text?.includes("no page"));
    expect(said).toEqual([
      'It makes no page yet. Say where in config.toml, as pages = ["website/status.html"] under [plugins.status], then press Reload.',
    ]);
  });

  it("doesn't say where to write a page once it is written, or can't be made as it is", async () => {
    const page = [pluginPart({ name: "page", run: "page.sh" })];
    await open(
      pluginsBody([
        confirmedPlugin({ id: "a", parts: page, state: "changed", changed: ["pages"] }),
        confirmedPlugin({
          id: "b",
          parts: page,
          state: "unusable",
          problem: "no project is called webiste",
        }),
        confirmedPlugin({ id: "c", parts: page, state: "changed", changed: ["files"] }),
      ]),
    );
    expect(words("li p").filter((text) => text?.includes("no page"))).toEqual([
      expect.stringContaining("[plugins.c]"),
    ]);
  });

  it("names each page that another plugin makes, and which does", async () => {
    await open(
      pluginsBody([
        confirmedPlugin({
          pages: ["a/x.html", "a/y.html", "a/z.html", "a/mine.html"],
          madeByOthers: [
            { page: "a/x.html", plugin: "board" },
            { page: "a/y.html", plugin: "notes" },
          ],
        }),
        confirmedPlugin({
          id: "week",
          pages: ["a/x.html", "a/y.html", "a/z.html"],
          madeByOthers: ["a/x.html", "a/z.html"].map((page) => ({ page, plugin: "board" })),
        }),
      ]),
    );
    expect(words("li p").filter((text) => text?.includes("by name"))).toEqual([
      "a/x.html is made by board, which comes first by name.",
      "a/y.html is made by notes, which comes first by name.",
      "a/x.html, a/z.html are made by board, which comes first by name.",
    ]);
  });

  it("shows one with no title by its name", async () => {
    await open(pluginsBody([confirmedPlugin({ title: null, wontRun: "it is old", parts: [] })]));
    expect([words("li h3"), words(".settings-said")]).toEqual([
      ["tickets"],
      ["It doesn't run, as it is old."],
    ]);
  });

  it("offers Stop only while a confirmation is in force, and nothing to read where nothing can be", async () => {
    await open(
      pluginsBody([
        pluginRow({ id: "new" }),
        confirmedPlugin({ id: "on" }),
        confirmedPlugin({ id: "changed", state: "changed", changed: ["files"] }),
        confirmedPlugin({ id: "gone", state: "missing" }),
        pluginRow({ id: "off", state: "stopped" }),
        pluginRow({ id: "bad", state: "unusable", problem: "it has no title" }),
      ]),
    );
    expect(names()).toEqual([
      "Read and confirm, new",
      "Read, on",
      "Stop, on",
      "Read the change, changed",
      "Stop, changed",
      "Stop, gone",
      "Read and confirm, off",
    ]);
  });

  it("says how each part last ran, and what a failed run said", async () => {
    const problem = "it ended with exit code 1\ncurl: (22) error: 401";
    await open(
      pluginsBody([
        confirmedPlugin({
          pages: ["a/x.html"],
          parts: [
            pluginPart(),
            pluginPart({ name: "alerts", lastRun: { at: AT, problem: null } }),
            pluginPart({ name: "page", lastRun: { at: AT, problem } }),
          ],
        }),
      ]),
    );
    expect([words("li p").slice(2), words("li pre")]).toEqual([
      [
        "Labels links: runs links.sh, for up to 60 seconds. It hasn't run since Bazhen started.",
        `Sends alerts: runs links.sh, for up to 60 seconds. Last ran ${when(AT)}.`,
        `Makes a page: runs links.sh, for up to 60 seconds. Failed ${when(AT)}:`,
        "Its page: a/x.html",
      ],
      [problem],
    ]);
  });

  it("says which plugins get a link first that a later one wants too", async () => {
    const rows = [[], ["a"], ["a", "b"], ["a", "b", "c"]].map((behind, at) =>
      confirmedPlugin({ id: `p${at}`, parts: [pluginPart({ behind })] }),
    );
    await open(pluginsBody(rows));
    expect(words("li p").filter((text) => text?.includes("by name"))).toEqual([
      "A link that a wants too goes there, as it is first by name.",
      "A link that a or b wants too goes there, as they are first by name.",
      "A link that a, b or c wants too goes there, as they are first by name.",
    ]);
  });

  it("says which plugin sends the alerts where a later one has them too", async () => {
    const rows = [[], ["a"], ["a", "b"]].map((behind, at) =>
      confirmedPlugin({ id: `p${at}`, parts: [pluginPart({ name: "alerts", behind })] }),
    );
    await open(pluginsBody(rows));
    expect(words("li p").filter((text) => text?.includes("by name"))).toEqual([
      "a sends the alerts, as it is first by name.",
      "a sends the alerts, as it is first by name.",
    ]);
  });

  it("says that a folder isn't used, how many more wait, and what is wrong with the folder", async () => {
    const problems = ["can't read plugins/: EACCES", "[plugins] isn't a table"];
    await open(pluginsBody([pluginRow({ besideUnused: true })], [], { problems, more: 3 }));
    const all = words("section p");
    expect([
      words("[role=alert]"),
      all.includes("The folder plugins/tickets isn't used, as config.toml names another for it."),
      all.at(-1),
    ]).toEqual([
      ["can't read plugins/: EACCES.", "[plugins] isn't a table."],
      true,
      "3 more wait for you. Confirm or remove some of those above to see them.",
    ]);
  });

  it("draws what a plugin says as text, never as HTML or a link", async () => {
    const text = '<a href="https://a.example">https://a.example</a><img src=x>';
    await open(
      pluginsBody([
        confirmedPlugin({
          title: text,
          problem: text,
          state: "unusable",
          pages: [text],
          folder: text,
          parts: [pluginPart({ run: text, lastRun: { at: AT, problem: text } })],
        }),
      ]),
    );
    expect([words("li h3"), words("li pre"), words("a, img")]).toEqual([[text], [text], []]);
  });

  it("stops a plugin, and puts focus on the heading as the button goes", async () => {
    const { acted } = await open(pluginsBody([confirmedPlugin()]), () => undefined);
    await press("Stop, tickets");
    expect([acted(), document.activeElement?.textContent]).toEqual([
      ["/v1/plugins/tickets/stop"],
      "Plugins",
    ]);
  });

  it("says it isn't known whether a plugin stopped when no answer came back", async () => {
    await open(pluginsBody([confirmedPlugin()]), lost);
    await press("Stop, tickets");
    expect(words("[role=alert]")).toEqual([
      "It isn't known whether it stopped: couldn't reach the daemon",
    ]);
  });

  it.each([
    ["stopped", pluginRow({ state: "stopped" })],
    [
      "confirmed again",
      confirmedPlugin({ confirmation: { ...CONFIRMATION, at: "2026-12-23T11:00:00.000Z" } }),
    ],
  ])("drops what came of a stop once the plugin shows as %s", async (_, row) => {
    const { serve } = await open(pluginsBody([confirmedPlugin()]), lost);
    await press("Stop, tickets");
    serve(pluginsBody([confirmedPlugin({ title: "Tickets" })]));
    const unmoved = words("[role=alert]").length;
    serve(pluginsBody([row]));
    expect([unmoved, words("[role=alert]")]).toEqual([1, []]);
  });

  it("opens a plugin's files under its title", async () => {
    await open(pluginsBody([pluginRow()]), () => pluginOffer());
    await press("Read and confirm, tickets");
    await act(() => new Promise((resolve) => requestAnimationFrame(resolve)));
    await settle();
    expect([words(".sheet-header h2"), words(".plugin-file-name")]).toEqual([
      ["Jira tickets"],
      ["links.sh", "plugin.toml"],
    ]);
  });

  it("shows the latest confirmations and stops, though no plugin is left", async () => {
    await open(pluginsBody([], [pluginChange({ stopped: true })]));
    expect(words(".settings-changes summary")[0]).toContain("tickets stopped on Phone");
  });

  it("keeps a device's id folded under its line", async () => {
    await open(pluginsBody([], [pluginChange()]));
    const line = document.querySelector("details");
    expect([line?.open, line?.querySelector("code")?.textContent]).toEqual([
      false,
      CONFIRMATION.deviceId,
    ]);
  });
});
