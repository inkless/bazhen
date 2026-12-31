// @vitest-environment happy-dom
import { treeRoom } from "@bazhen/web-ui/page-tree.fixture.ts";
import { act, createElement, type ReactElement } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { framed } from "../../shell/frame.fixture.ts";
import { FrameContext } from "../../shell/frame.ts";
import { FIND_EVENT, type Told, followFinds } from "../../shell/find-in-page.ts";
import { asksLevel, fileRow, levelsOf, shelfOf } from "../../subjects/notebook-level.fixture.ts";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { NOW, ago, fleetBody, wireAgent } from "../fleet/fleet.fixture.ts";
import {
  type NotebookChoices,
  NotebookChoicesProvider,
  useNotebookChoices,
} from "../notebook/choices.tsx";
import { FolderLink } from "../notebook/FolderLink.tsx";
import { mounted } from "../needs-you/needs.fixture.ts";
import { press, settle } from "../tasks/forms.fixture.ts";
import type { SizeClass } from "../../shell/Shell.tsx";
import { NotebookFileScreen } from "./NotebookFileScreen.tsx";
import { ASKING, ASKS, fileAt, shelving } from "./task-files.fixture.ts";

const { mount, unmount } = mounted();
let takeRoom: () => void;
beforeEach(() => {
  takeRoom = treeRoom();
});
afterEach(() => {
  unmount();
  takeRoom();
  vi.unstubAllGlobals();
  window.history.replaceState(null, "", "/");
});

/** What the daemon reads in `ASKING`, or why it couldn't. */
const decisions = () => ({ ...ASKS, address: "tasks/LK-214/a.html" });
const fail = () => {
  throw new Error("no answer came");
};

/** An image the browser has read as soon as it is asked for. */
class Loaded extends Image {
  constructor() {
    super();
    queueMicrotask(() => act(() => void this.dispatchEvent(new Event("load"))));
  }
}

const MB = 1024 * 1024;

type Answer = (path: string) => unknown;
/** Answers as `there` does where what is asked for has `part` in its path, and as `here` does if not. */
const eitherFolder =
  (part: string, there: Answer, here: Answer): Answer =>
  (path) =>
    (path.includes(part) ? there : here)(path);

/** The page of the file at `path` of LK-214's folder, over a notebook that `answer` answers for. */
async function reader(
  path: string,
  answer: (path: string) => unknown,
  size: SizeClass = "large",
  folder = "tasks/LK-214",
) {
  const page = mount(answer);
  const frame = framed();
  const screen = createElement(NotebookFileScreen, {
    path: `${folder}/${path}`,
    size,
    now: NOW,
  });
  window.history.replaceState(window.history.state, "", `/notebook/${folder}/${path}`);
  page.render(createElement(FrameContext, { value: frame.ways }, screen));
  await settle();
  const texts = (selector: string) =>
    [...page.element.querySelectorAll(selector)].map((e) => e.textContent);
  const asked = () => page.fake.sent.flatMap((sent) => (sent.type === "file" ? [sent.path] : []));
  return { ...page, texts, asked, dropped: frame.dropped };
}

/** Has the app read again what is open, as when the person comes back to it. */
const readAgain = async () => {
  await act(async () => void document.dispatchEvent(new Event("visibilitychange")));
  await settle();
};

/** Presses the button in a page's line that begins with `name`, or is called that. */
const pressPanel = (element: HTMLElement, name: string) =>
  act(async () =>
    [...element.querySelectorAll<HTMLElement>(".reader-room-buttons button")]
      .find((one) => (one.getAttribute("aria-label") ?? one.textContent).startsWith(name))
      ?.click(),
  );

/** What the daemon was told of the files the person opened. */
const saidOpened = (sent: ReturnType<typeof mount>["fake"]["sent"]) =>
  sent.flatMap((one) =>
    one.type === "act" && one.path === "/v1/notebook-opened" ? [one.body] : [],
  );

/** The way back from a file of LK-214 opened from `from`, or by its address: what it says, and where to. */
async function backFrom(from: string | null) {
  const answer = shelving([fileAt("a.txt")], { "a.txt": "x" });
  window.history.replaceState(from === null ? null : { from }, "", "/notebook/tasks/LK-214/a.txt");
  const { fake, element } = await reader("a.txt", answer);
  const fleet = fake.sent.find((s) => s.type === "open" && s.view === "agents");
  if (fleet?.type !== "open") throw new Error("the agents weren't asked for");
  act(() => fake.view(fleet.sub, fleetBody([wireAgent(1, { name: "LK-203" })])));
  const link = element.querySelector(".bz-way-back");
  const back = [link?.textContent, link?.getAttribute("href")];
  unmount();
  return back;
}

/** `a.txt` and `b.txt` of a task's folder in a project, for `reader`. */
const inProject = (of: { project: string; path: string; below: string }) => {
  const files = ["a.txt", "b.txt"].map((name) => fileAt(name, { address: `${of.path}/${name}` }));
  return [shelving(files, {}, of), "large", of.path] as const;
};

/** What the list at `selector` is drawn in over the page; null while it isn't. */
const overWhat = (selector: string) => {
  const list = document.querySelector(selector);
  if (list === null) return null;
  return list.closest(".sheet") === null ? list.closest(".popover") && "popover" : "sheet";
};

/** The text of each `selector` in `region`, one that is current with a star. */
const marked = (region: Element | null, selector: string) =>
  [...(region?.querySelectorAll(selector) ?? [])].map(
    (one) => `${one.hasAttribute("aria-current") ? "*" : ""}${one.textContent}`,
  );

/** What stands over the files in `region`, the folder they start at with a star. */
const above = (region: Element | null) => marked(region, ".beside-head :is(button, a)");

/** The rows of the tree in `region`, the page that is open with a star. */
const rowsOf = (region: Element | null) =>
  [...(region?.querySelectorAll(".page-tree-row") ?? [])].map(
    (row) =>
      `${row.matches("[data-current], [data-holds-current]") ? "*" : ""}${row.querySelector(".page-tree-name")?.textContent}`,
  );

async function pressRow(region: Element | null, name: string) {
  const names = [...(region?.querySelectorAll(".page-tree-name") ?? [])];
  const found = names.find(({ textContent }) => textContent === name);
  act(() => void found?.dispatchEvent(new MouseEvent("click", { bubbles: true, detail: 0 })));
  await settle();
}

const rowNamed = (region: Element, name: string) =>
  [...region.querySelectorAll<HTMLElement>(".page-tree-row")].find(
    (row) => row.querySelector(".page-tree-name")?.textContent === name,
  );

/** Where an element is that has only what is current far down in it. */
function farDown(this: Element) {
  return new DOMRect(0, this.matches("[aria-current]") ? 5_000 : 0);
}

const title = (region: Element) => region.querySelector("h1 .reader-wide")?.textContent;

/** The page of a file of LK-214 or of LK-9, which are both in the notebook; one of LK-9's waits for `answers`. */
function twoTasks() {
  const theirs = {
    path: "tasks/LK-9",
    task: { id: wireId("task", 9), shortId: "LK-9", title: "Else" },
  };
  const other = [fileAt("x.txt", { address: "tasks/LK-9/x.txt" })];
  const both = levelsOf(
    shelfOf([fileRow("tasks/LK-9/x.txt"), fileRow("tasks/LK-214/a.txt")], {
      "tasks/LK-9": { task: theirs.task },
      "tasks/LK-214": {
        task: { id: wireId("task", 1), shortId: "LK-214", title: "Keep the cart" },
      },
    }),
  );
  const waiting = Promise.withResolvers<void>();
  const there: Answer = async (path) => {
    await waiting.promise;
    return shelving(other, { "x.txt": "theirs" }, theirs)(path);
  };
  const files = eitherFolder("LK-9/", there, shelving([fileAt("a.txt")], { "a.txt": "ours" }));
  const page = mount((path) => (asksLevel(path) ? both(path) : files(path)));
  const at = async (path: string) => {
    window.history.replaceState(null, "", `/notebook/${path}`);
    page.render(createElement(NotebookFileScreen, { path, size: "large", now: NOW }));
    await settle();
  };
  const answers = async () => {
    waiting.resolve();
    await settle();
  };
  return { page, at, answers };
}

async function goUp(region: Element | null, name: string) {
  const steps = [...(region?.querySelectorAll<HTMLElement>(".beside-head button") ?? [])];
  act(() => steps.find(({ textContent }) => textContent === name)?.click());
  await settle();
}

const linkTo = (address: string) => [
  [`/v1/files/tasks/LK-214/${address}?ticket=a-ticket`, "_blank", "noopener noreferrer"],
];

const IN_BROWSER = "Open it in your browser. Pictures it takes from other files don't show there.";

describe("NotebookFileScreen", () => {
  it("reads the file at the address its folder's list gives it", async () => {
    const odd = fileAt("a b/100%.txt");
    const answer = shelving([odd], { [odd.path]: "hello" });
    const { texts, asked, dropped } = await reader("a b/100%.txt", answer);
    expect(asked()).toEqual(["/v1/files/tasks/LK-214/a%20b/100%25.txt"]);
    expect(texts(".reader-choice, .reader-text")).toEqual(["a b/100%.txt", "hello"]);
    expect(dropped()).toBe(0);
  });

  it("asks for nothing at an address of no file, and leads back", async () => {
    const { texts, asked, element, dropped } = await reader(
      "Plan.md",
      shelving([fileAt("plan.md")]),
    );
    expect(asked()).toEqual([]);
    expect(texts(".empty-state-title")).toEqual(["There's no such file in the notebook."]);
    expect(element.querySelector("a")?.getAttribute("href")).toBe("/notebook");
    expect(dropped()).toBe(1);
  });

  it("goes to the address the file has now, with no step back to the one it had", async () => {
    const moved = fileAt("plan.md", { address: "projects/lark/tasks/LK-214/plan.md" });
    const now = shelving([moved]);
    window.history.replaceState({ from: "/tasks" }, "", "/notebook/tasks/LK-214/plan.md");
    const steps = window.history.length;
    await reader("plan.md", (path) =>
      now(path.replace("notebook/tasks", "notebook/projects/lark/tasks")),
    );
    expect([window.location.pathname, window.history.length - steps]).toEqual([
      "/notebook/projects/lark/tasks/LK-214/plan.md",
      0,
    ]);
    expect(window.history.state).toEqual({ from: "/tasks" });
  });

  it("leads by its project to the notebook's first page, on all of that project's folders", async () => {
    const seen: NotebookChoices[] = [];
    const Choices = () => {
      seen.push(useNotebookChoices());
      return null;
    };
    const answer = shelving([fileAt("a.txt")], { "a.txt": "x" }, { project: "larkspur" });
    const page = mount(answer);
    const screen = createElement(NotebookFileScreen, {
      path: "tasks/LK-214/a.txt",
      size: "large",
      now: NOW,
    });
    page.render(createElement(NotebookChoicesProvider, null, screen, createElement(Choices)));
    await settle();
    act(() => seen.at(-1)?.find("plan"));
    act(() => page.element.querySelector<HTMLElement>(".reader-title p a")?.click());
    expect(window.location.pathname).toBe("/notebook");
    expect(seen.at(-1)).toMatchObject({ picked: { project: "larkspur" }, query: "" });
  });

  it("names its folder, its project and its age, and leads from over the files to the task", async () => {
    const of = {
      project: "larkspur",
      path: "projects/lark-20a2/tasks/LK-214",
      below: "tasks/LK-214",
    };
    const { texts, element } = await reader("a.txt", ...inProject(of));
    expect(texts(".reader-title p")).toEqual(["larkspur / LK-2142.1 KB · written 1h ago"]);
    expect(above(element)).toEqual(["Notebook", "larkspur", "*LK-214", "Keep the cart"]);
    expect(element.querySelector(".beside-head a")?.getAttribute("href")).toBe("/tasks/LK-214");
    unmount();
    const none = { address: "a.txt" };
    const answer = shelving([fileAt("a.txt", none)], {}, { task: null, below: "", path: "" });
    const page = mount(answer);
    window.history.replaceState(null, "", "/notebook/a.txt");
    page.render(createElement(NotebookFileScreen, { path: "a.txt", size: "large", now: NOW }));
    await settle();
    expect([above(page.element), rowsOf(page.element)]).toEqual([["*Notebook"], ["*a.txt"]]);
  });

  it("opens the files at the page, a folder opening and closing where it is", async () => {
    const files = [fileAt("a.txt"), fileAt("img/b.txt"), fileAt("img/deep/c.txt")];
    const { element } = await reader("img/b.txt", shelving(files));
    expect(rowsOf(element)).toEqual(["img", "deep", "*b.txt", "a.txt"]);
    await pressRow(element, "img");
    expect(rowsOf(element)).toEqual(["*img", "a.txt"]);
  });

  it("goes up to a folder from its top, all closed, and back to the task", async () => {
    const of = {
      project: "larkspur",
      path: "projects/lark-20a2/tasks/LK-214",
      below: "tasks/LK-214",
    };
    const { element } = await reader("a.txt", ...inProject(of));
    await goUp(element, "larkspur");
    expect([above(element), rowsOf(element)]).toEqual([
      ["Notebook", "*larkspur", "LK-214"],
      ["*tasks"],
    ]);
    await pressRow(element, "tasks");
    expect(rowsOf(element)).toEqual(["tasks", "*LK-214 Keep the cart"]);
    await goUp(element, "Notebook");
    expect(rowsOf(element)).toEqual(["*larkspur"]);
    await goUp(element, "LK-214");
    expect(rowsOf(element)).toEqual(["*a.txt", "b.txt"]);
  });

  it("stays where the person put it for a page in it, and starts again for one outside", async () => {
    const theirs = {
      path: "tasks/LK-9",
      task: { id: wireId("task", 9), shortId: "LK-9", title: "Else" },
    };
    const other = [fileAt("x.txt", { address: "tasks/LK-9/x.txt" })];
    const ours = shelving([fileAt("a.txt"), fileAt("img/b.txt")]);
    const page = mount(eitherFolder("LK-9", shelving(other, {}, theirs), ours));
    const at = async (path: string) => {
      window.history.replaceState(null, "", `/notebook/${path}`);
      page.render(createElement(NotebookFileScreen, { path, size: "large", now: NOW }));
      await settle();
      return [above(page.element), rowsOf(page.element)];
    };
    await at("tasks/LK-214/a.txt");
    await goUp(page.element, "Notebook");
    expect(await at("tasks/LK-214/img/b.txt")).toEqual([
      ["*Notebook", "LK-214"],
      ["tasks", "LK-214 Keep the cart", "img", "*b.txt", "a.txt"],
    ]);
    await goUp(page.element, "LK-214");
    expect(await at("tasks/LK-9/x.txt")).toEqual([["Notebook", "*LK-9", "Else"], ["*x.txt"]]);
  });

  it("keeps the files beside it, what is open in them and focus while another task's page is read", async () => {
    const { page, at, answers } = twoTasks();
    await at("tasks/LK-214/a.txt");
    const { element } = page;
    await goUp(element, "Notebook");
    await pressRow(element, "tasks");
    await pressRow(element, "LK-9 Else");
    const open = rowsOf(element);
    expect(open).toEqual(["tasks", "LK-9 Else", "x.txt", "*LK-214 Keep the cart"]);
    const row = rowNamed(element, "x.txt");
    act(() => row?.focus());
    await at("tasks/LK-9/x.txt");
    // It isn't answered yet.
    expect([title(element), rowsOf(element)]).toEqual([
      "x.txt",
      ["tasks", "LK-9 Else", "*x.txt", "LK-214 Keep the cart"],
    ]);
    expect(element.querySelector(".reader-text")).toBeNull();
    await answers();
    expect([above(element), rowsOf(element).length]).toEqual([["*Notebook", "LK-9"], 4]);
    expect(element.querySelector(".reader-text")?.textContent).toBe("theirs");
    expect(row?.contains(document.activeElement)).toBe(true);
  });

  it("has its files as they were once the window is wide again", async () => {
    const measures: ((entries: readonly unknown[]) => void)[] = [];
    vi.stubGlobal(
      "ResizeObserver",
      class {
        constructor(measure: (entries: readonly unknown[]) => void) {
          measures.push(measure);
        }
        observe = () => undefined;
        unobserve = () => undefined;
        disconnect = () => undefined;
      },
    );
    const { element } = await reader("a.txt", shelving([fileAt("a.txt"), fileAt("img/b.txt")]));
    await goUp(element, "Notebook");
    await pressRow(element, "tasks");
    const before = rowsOf(element);
    const room = element.querySelector(".reader-room");
    const measured = async (width: number) => {
      Object.defineProperty(room, "clientWidth", { configurable: true, value: width });
      act(() => {
        for (const measure of measures) measure([]);
      });
      await settle();
      return rowsOf(element);
    };
    expect([before.length, await measured(500)]).toEqual([2, []]);
    expect(await measured(1_400)).toEqual(before);
  });

  it("has its files as wide as they were dragged, and no wider than leaves the page its room", async () => {
    const { element } = await reader("a.txt", shelving([fileAt("a.txt")]));
    const edge = () => element.querySelector("[role=separator]");
    const width = () => element.querySelector<HTMLElement>(".reader-files")?.style.inlineSize;
    expect([width(), edge()?.getAttribute("aria-valuemin")]).toEqual(["280px", "200"]);
    for (const type of ["keydown", "keyup"]) {
      const key = new KeyboardEvent(type, { key: "ArrowRight", bubbles: true });
      act(() => void edge()?.dispatchEvent(key));
    }
    expect(width()).toBe("296px");
  });

  it("puts away what stands beside a page, each by its button, and all but the answers at once", async () => {
    const own = shelving([fileAt("a.html")], { "a.html": ASKING });
    const { element } = await reader("a.html", eitherFolder("-decisions/", decisions, own));
    await settle();
    const beside = () => [
      element.querySelector(".reader-files") !== null,
      element.querySelector(".answers") !== null,
      ...[...element.querySelectorAll(".reader-room-buttons button")].map((one) =>
        one.getAttribute("aria-pressed"),
      ),
    ];
    const seen = [beside()];
    for (const name of ["Files", "Focus on the page", "Focus on the page", "Answers"]) {
      await pressPanel(element, name);
      seen.push(beside());
    }
    expect(seen).toEqual([
      [true, true, "true", "true", "false"],
      [false, true, "false", "true", "false"],
      [false, true, "false", "true", "true"],
      [false, true, "false", "true", "false"],
      [false, false, "false", "false", "false"],
    ]);
  });

  it("counts on the answers' button what is still open", async () => {
    const own = shelving([fileAt("a.html")], { "a.html": ASKING });
    const { element } = await reader("a.html", eitherFolder("-decisions/", decisions, own));
    await settle();
    const count = () => element.querySelector(".reader-open")?.textContent;
    const before = count();
    await act(async () => element.querySelector<HTMLElement>(".answers input")?.click());
    expect([before, count()]).toEqual(["3 open", "2 open"]);
  });

  it("picks beside the page what is pressed in it, takes nothing back by a second press, and picks nothing once the page asks something else", async () => {
    // A browser that leaves the page as it is where it blocks a link.
    vi.stubGlobal("CSS", { supports: () => false, escape: String });
    const files = [fileAt("a.html"), fileAt("slow.png")];
    const texts: Record<string, unknown> = { "a.html": ASKING };
    const asked = decisions();
    const own = eitherFolder(
      "files/tasks/LK-214/slow.png",
      () => new Promise(() => undefined),
      shelving(files, texts),
    );
    const { element } = await reader(
      "a.html",
      eitherFolder("-decisions/", () => asked, own),
    );
    await settle();
    const drawn = () => String(element.querySelector("iframe")?.getAttribute("srcdoc"));
    const page = new DOMParser().parseFromString(drawn(), "text/html");
    const pressIt = async (label: string) => {
      const link = page.querySelector(`[aria-label="Pick ${label}"]`);
      const blockedURI = link?.getAttribute("href");
      const event = Object.assign(new Event("securitypolicyviolation"), { blockedURI });
      await act(async () => void document.dispatchEvent(event));
      const one = element.querySelector("[data-number]");
      const picked = one?.querySelector("input:checked")?.closest("label")?.textContent;
      return [one?.getAttribute("data-number"), picked];
    };
    await pressPanel(element, "Answers");
    expect(element.querySelector(".answers")).toBeNull();
    expect(await pressIt("No")).toEqual(["2", "No"]);
    expect(await pressIt("No")).toEqual(["2", "No"]);
    await pressPanel(element, "Answers");
    // It has a picture now that takes long to read, so the page stands as it was.
    const before = drawn();
    texts["a.html"] = `<img src="slow.png">${ASKING}`;
    files[0] = fileAt("a.html", { modifiedAt: ago(60) });
    await readAgain();
    asked.decisions = ASKS.decisions.map((one) => ({ ...one, shown: "9".repeat(64) }));
    await readAgain();
    expect(drawn()).toBe(before);
    await pressIt("Yes");
    expect(element.querySelector(".answers")).toBeNull();
  });

  it("has the outline in its button while a page is focused on", async () => {
    const text = "# One\n\n## Two\n";
    const { element } = await reader("a.md", shelving([fileAt("a.md")], { "a.md": text }));
    const isBeside = () => element.querySelector(".reader-outline") !== null;
    const before = isBeside();
    await pressPanel(element, "Focus on the page");
    expect([before, isBeside()]).toEqual([true, false]);
    expect(element.querySelector(".reader[data-focus] > .reader-head > .reader-narrow")).not.toBe(
      null,
    );
  });

  it.each([
    ["compact", []],
    ["medium", ["Files"]],
  ] as const)("offers no focus in a %s window, which has no fleet beside it", async (size, had) => {
    const answer = shelving([fileAt("a.txt")]);
    const wide = await reader("a.txt", answer);
    const wideHas = wide.element.querySelectorAll('[aria-label="Focus on the page"]').length;
    const { element, texts } = await reader("a.txt", answer, size);
    const has = element.querySelectorAll('[aria-label="Focus on the page"]').length;
    expect([wideHas, has]).toEqual([1, 0]);
    expect(texts(".reader-room-buttons button")).toEqual(had);
  });

  it("goes back to the page the person came from by its name, and to its task from an address", async () => {
    const back = [
      await backFrom(null),
      await backFrom("/tasks/LK-9"),
      await backFrom(`/agents/${wireId("agent", 1)}`),
      await backFrom(`/agents/${wireId("agent", 1)}/files/tasks/LK-214/a.txt`),
      await backFrom("/needs-you"),
    ];
    expect(back).toEqual([
      ["Back to LK-214", "/tasks/LK-214"],
      ["Back to LK-9", "/tasks/LK-9"],
      ["Back to @LK-203", `/agents/${wireId("agent", 1)}`],
      ["Back to @LK-203", `/agents/${wireId("agent", 1)}/files/tasks/LK-214/a.txt`],
      ["Back to Needs you", "/needs-you"],
    ]);
  });

  it("copies its address, but on a phone, which has no room for it", async () => {
    window.history.replaceState(null, "", "/notebook/tasks/LK-214/a.txt");
    const answer = shelving([fileAt("a.txt")], { "a.txt": "x" });
    const { host } = await reader("a.txt", answer);
    await press("Copy link");
    expect(host.copied).toEqual([window.location.href]);
    unmount();
    const phone = await reader("a.txt", answer, "compact");
    expect(phone.texts(".reader-head > button")).toEqual([]);
  });

  it("follows a link out of its folder, and none to a file its folder would list", async () => {
    const text = "[a](../LK-9/plan.md) [b](notes.md) [c](gone.md) [d](files) [e](../../../x.md)";
    const files = [fileAt("a.md"), fileAt("notes.md"), fileAt("files/x.txt")];
    const { element } = await reader("a.md", shelving(files, { "a.md": text }));
    const links = [...element.querySelectorAll(".md a")];
    expect(links.map((a) => [a.textContent, a.getAttribute("href")])).toEqual([
      ["a", "/notebook/tasks/LK-9/plan.md"],
      ["b", "/notebook/tasks/LK-214/notes.md"],
    ]);
  });

  it("shows a picture of another folder as a link to its page, and doesn't read it", async () => {
    const text = "![The cart](../LK-9/cart.png)";
    const { element, texts, asked } = await reader(
      "a.md",
      shelving([fileAt("a.md")], { "a.md": text }),
    );
    expect(texts(".md-picture")).toEqual(["Picture: The cart (in another folder)"]);
    expect(element.querySelector(".md-picture a")?.getAttribute("href")).toBe(
      "/notebook/tasks/LK-9/cart.png",
    );
    expect(asked()).toEqual(["/v1/files/tasks/LK-214/a.md"]);
  });

  it("keeps the files beside it as it goes to another of them", async () => {
    const answer = shelving([fileAt("a.txt"), fileAt("b.txt")], { "a.txt": "x", "b.txt": "y" });
    const page = mount(answer);
    const at = (path: string) =>
      page.render(
        createElement(NotebookFileScreen, {
          path: `tasks/LK-214/${path}`,
          size: "large",
          now: NOW,
        }),
      );
    at("a.txt");
    await settle();
    const list = page.element.querySelector(".reader-files");
    at("b.txt");
    expect(page.element.querySelector("h1")?.textContent).toContain("b.txt");
    expect(page.element.querySelector(".reader-files")).toBe(list);
    await settle();
    expect(page.element.querySelector(".reader-text")?.textContent).toBe("y");
  });

  it("says a file was opened once it is drawn, once a visit however often it is read", async () => {
    const files = [fileAt("a.txt"), fileAt("b.txt")];
    let texts = { "a.txt": "x", "b.txt": "y" };
    const page = mount((path) => shelving(files, texts)(path));
    const said = () => saidOpened(page.fake.sent);
    const at = async (path: string) => {
      page.render(
        createElement(NotebookFileScreen, {
          path: `tasks/LK-214/${path}`,
          size: "large",
          now: NOW,
        }),
      );
      const before = said().length;
      await settle();
      return before;
    };
    expect(await at("a.txt")).toBe(0);
    files[0] = fileAt("a.txt", { modifiedAt: ago(1) });
    texts = { ...texts, "a.txt": "x, and more" };
    act(() => page.fake.up());
    await settle();
    expect(page.element.querySelector(".reader-text")?.textContent).toBe("x, and more");
    expect(said()).toEqual([{ address: "tasks/LK-214/a.txt" }]);
    expect(await at("b.txt")).toBe(1);
    expect(said()).toEqual(["a.txt", "b.txt"].map((name) => ({ address: `tasks/LK-214/${name}` })));
  });

  it("says nothing of a file it can't draw", async () => {
    const { fake } = await reader("b.txt", shelving([fileAt("a.txt")]));
    expect(saidOpened(fake.sent)).toEqual([]);
  });

  it("says so of a file that is too large, without asking for it, and of one that grew so since", async () => {
    const large = fileAt("a.log", { bytes: 10 * MB + 1 });
    const grown = fileAt("b.log", { bytes: MB });
    const answer = shelving([large, grown], { "b.log": "x".repeat(MB + 1) });
    const first = await reader("a.log", answer);
    expect([first.asked(), first.texts(".reader-said")]).toEqual([
      [],
      ["It is too large to show here: 1 MB is the most, or 10 MB for a web page or a picture."],
    ]);
    unmount();
    const second = await reader("b.log", answer);
    expect(second.texts(".reader-said")[0]).toContain("It is too large to show here");
    expect(second.texts(".reader-text")).toEqual([]);
  });

  it("offers the browser, at its own address, for a web page it can't show and for nothing else", async () => {
    const refused = `<p ${Array.from({ length: 501 }, (_, i) => `a${i}`).join(" ")}>`;
    const answer = shelving(
      [
        fileAt("a b/large.html", { bytes: 10 * MB + 1 }),
        fileAt("large.log", { bytes: 10 * MB + 1 }),
        fileAt("refused.html"),
        fileAt("refused-over.html"),
        fileAt("drawn.html"),
      ],
      {
        "refused.html": refused,
        "refused-over.html": refused.padEnd(MB + 1),
        "drawn.html": "<p>Hi</p>",
      },
    );
    const offered = async (path: string) => {
      const { element } = await reader(path, answer);
      await vi.waitFor(async () => {
        await settle();
        expect(element.querySelector("iframe, .reader-said")).not.toBeNull();
      });
      const links = [...element.querySelectorAll<HTMLAnchorElement>(".reader-said a")].map(
        (link) => [link.getAttribute("href"), link.target, link.rel],
      );
      unmount();
      return links;
    };
    expect(await offered("a b/large.html")).toEqual(linkTo("a%20b/large.html"));
    expect(await offered("refused.html")).toEqual(linkTo("refused.html"));
    expect(await offered("refused-over.html")).toEqual(linkTo("refused-over.html"));
    expect(await offered("large.log")).toEqual([]);
    expect(await offered("drawn.html")).toEqual([]);
  });

  it("draws a web page over 1 MB, but never shows one as its text", async () => {
    const start = "<title>x</title><p>Hi</p>";
    const refused = `<p ${Array.from({ length: 501 }, (_, i) => `a${i}`).join(" ")}>`;
    const texts = {
      "most.html": start.padEnd(MB),
      "over.html": start.padEnd(MB + 1),
      "refused.html": refused.padEnd(MB),
      "refused-over.html": refused.padEnd(MB + 1),
    };
    const answer = shelving(
      Object.keys(texts).map((path) => fileAt(path)),
      texts,
    );
    const shown = async (path: string) => {
      const { element, texts: all } = await reader(path, answer);
      await vi.waitFor(async () => {
        await settle();
        expect(element.querySelector("iframe, .reader-said")).not.toBeNull();
      });
      const said = all(".reader-said");
      const has = ["iframe", ".reader-text"].map((one) => element.querySelector(one) !== null);
      const buttons = all(".reader-head > button").filter((name) => name?.startsWith("Show"));
      unmount();
      return [...has, ...buttons, ...said];
    };
    expect(await shown("most.html")).toEqual([true, false, "Show as text"]);
    expect(await shown("over.html")).toEqual([true, false]);
    expect(await shown("refused.html")).toEqual([
      false,
      true,
      "It can't be drawn here as a page, so this is its text.",
      IN_BROWSER,
    ]);
    expect(await shown("refused-over.html")).toEqual([
      false,
      false,
      "It can't be drawn here as a page, and is too large to show as its text: 1 MB is the most.",
      IN_BROWSER,
    ]);
  });

  it("doesn't say there is no such file where the list may not be whole", async () => {
    const whole = shelving([fileAt("z.txt")]);
    const cut = shelving([fileAt("z.txt")], {}, { files: [fileAt("plan.md")], more: true });
    const { texts } = await reader("z.txt", cut);
    expect(texts(".empty-state-title")).toEqual([
      "The file isn't among those listed, and there may be more than these.",
    ]);
    unmount();
    expect((await reader("z.txt", whole)).texts(".empty-state-title")).toEqual([]);
  });

  it("says a file is neither text nor a picture, is empty, or can't be read, in the daemon's words", async () => {
    const files = ["a.png", "b.txt", "c.txt"].map((path) => fileAt(path));
    const refused = Promise.reject(new Error("someone else could change it"));
    refused.catch(() => undefined);
    const answer = shelving(files, { "a.png": "PNG\0", "b.txt": "", "c.txt": refused });
    const said: unknown[] = [];
    for (const { path } of files) {
      const { texts } = await reader(path, answer);
      said.push(texts(".reader-said"));
      unmount();
    }
    expect(said).toEqual([
      ["It is neither text nor a kind of picture that can be shown here."],
      ["The file is empty."],
      ["Couldn't read the file: someone else could change it"],
    ]);
  });

  it("offers the folder's files by its name, one that is alone too", async () => {
    const answer = shelving([fileAt("a/b.txt"), fileAt("c.txt")], { "a/b.txt": "x" });
    const { element } = await reader("a/b.txt", answer);
    const button = element.querySelector("h1 button");
    expect(button?.getAttribute("aria-label")).toBe("a/b.txt, choose another file");
    expect(element.querySelector("article")?.getAttribute("aria-label")).toBe("a/b.txt");
    act(() => void button?.dispatchEvent(new MouseEvent("click", { bubbles: true })));
    expect(button?.getAttribute("aria-expanded")).toBe("true");
    await settle();
    const sheet = document.querySelector(".reader-files-over");
    expect([above(sheet), rowsOf(sheet)]).toEqual([
      ["Notebook", "*LK-214", "Keep the cart"],
      ["a", "*b.txt", "c.txt"],
    ]);
    // The page that is open is there under the list.
    await pressRow(sheet, "b.txt");
    expect(button?.getAttribute("aria-expanded")).toBe("false");
    unmount();
    const alone = await reader("a.txt", shelving([fileAt("a.txt")], { "a.txt": "x" }));
    expect(alone.element.querySelector("h1 button")).not.toBeNull();
  });

  it.each([
    { size: "large", over: "popover" },
    { size: "medium", over: "popover" },
    { size: "compact", over: "sheet" },
  ] as const)("opens the files and the outline in a $over in a $size window", async (at) => {
    const files = [fileAt("a.md"), fileAt("b.md")];
    const pressed = async (selector: string) => {
      const { element } = await reader("a.md", shelving(files, { "a.md": "# One\n" }), at.size);
      act(() => element.querySelector<HTMLElement>(selector)?.click());
      await settle();
      const seen = [overWhat(".reader-files-over"), overWhat(".reader-outline-over")];
      unmount();
      return seen;
    };
    expect(await pressed("h1 button")).toEqual([at.over, null]);
    expect(await pressed(".reader-narrow button")).toEqual([null, at.over]);
  });

  it("goes to the heading picked in an outline that floats, once that has gone", async () => {
    const answer = shelving([fileAt("a.md")], { "a.md": "# One\n\n## Two\n" });
    const { element } = await reader("a.md", answer, "large");
    act(() => element.querySelector<HTMLElement>(".reader-narrow button")?.click());
    await settle();
    const [, two] = document.querySelectorAll<HTMLElement>(".reader-outline-over button");
    act(() => two?.click());
    await settle();
    expect(overWhat(".reader-outline-over")).toBeNull();
    expect(document.activeElement?.textContent).toBe("Two");
  });

  it("has one folder at a time over the page on a phone, the page's own first", async () => {
    const files = [fileAt("a.txt"), fileAt("img/b.txt")];
    const { element } = await reader("img/b.txt", shelving(files), "compact");
    act(() => element.querySelector<HTMLElement>("h1 button")?.click());
    await settle();
    const sheet = document.querySelector(".reader-files-over");
    const shown = () => marked(sheet, ".beside-into > *, .folder-row");
    expect(shown()).toEqual(["LK-214", "img", "*b.txt2.1 KB · 1h"]);
    // The path marks where the list starts only while that is what is listed.
    expect(above(sheet)).toEqual(["Notebook", "LK-214", "Keep the cart"]);
    act(() => sheet?.querySelector<HTMLElement>(".bz-way-back")?.click());
    await settle();
    expect(shown()).toEqual(["*img", "a.txt2.1 KB · 1h"]);
    expect(above(sheet)).toEqual(["Notebook", "*LK-214", "Keep the cart"]);
    act(() => sheet?.querySelector<HTMLElement>("button.folder-row")?.click());
    await settle();
    expect(shown()).toEqual(["LK-214", "img", "*b.txt2.1 KB · 1h"]);
    await goUp(sheet, "LK-214");
    expect(shown()).toEqual(["*img", "a.txt2.1 KB · 1h"]);
  });

  it("keeps no focus in the list once another file is picked in it, for the page to have", async () => {
    const files = [fileAt("a.txt"), fileAt("b.txt")];
    const { element } = await reader("a.txt", shelving(files), "compact");
    act(() => element.querySelector<HTMLElement>("h1 button")?.click());
    await settle();
    const row = document.querySelector<HTMLElement>('.reader-files-over a[href$="b.txt"]');
    act(() => row?.focus());
    expect(document.activeElement).toBe(row);
    act(() => row?.click());
    expect(window.location.pathname).toBe("/notebook/tasks/LK-214/b.txt");
    expect(document.activeElement).toBe(document.body);
  });

  it("leads on a phone from a project's folder to the notebook, where every project stands", async () => {
    const of = { project: "larkspur", path: "projects/lark-20a2", below: "", task: null };
    const files = [fileAt("a.txt", { address: `${of.path}/a.txt` })];
    const { element } = await reader("a.txt", shelving(files, {}, of), "compact", of.path);
    act(() => element.querySelector<HTMLElement>("h1 button")?.click());
    await settle();
    const sheet = document.querySelector(".reader-files-over");
    await goUp(sheet, "Notebook");
    act(() => sheet?.querySelector<HTMLElement>("button.folder-row")?.click());
    await settle();
    const back = sheet?.querySelector<HTMLElement>(".beside-into button");
    expect(back?.textContent).toBe("Notebook");
    act(() => back?.click());
    await settle();
    expect(marked(sheet, ".folder-row")).toEqual(["*larkspur"]);
  });

  it("brings the open file into sight in the sheet on a phone", async () => {
    const files = Array.from({ length: 30 }, (_, i) => fileAt(`${i}.txt`));
    const { element } = await reader("20.txt", shelving(files), "compact");
    const scrolledTo = vi.spyOn(Element.prototype, "scrollTo").mockReturnValue(undefined);
    const sheets = document.head.appendChild(document.createElement("style"));
    sheets.textContent = ".reader-files-over { overflow-y: auto; }";
    vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(farDown);
    act(() => element.querySelector<HTMLElement>("h1 button")?.click());
    await settle();
    sheets.remove();
    // The row's top, with the pane's 4,000 px and the row's about it.
    expect(scrolledTo).toHaveBeenLastCalledWith(0, 5_000);
    vi.restoreAllMocks();
  });

  it("lists the folder's files over the one that was opened to see them all, once", async () => {
    const files = [fileAt("a.txt"), fileAt("b.txt")];
    const first = fileAt("a.txt");
    const page = mount(shelving(files, { "a.txt": "x", "b.txt": "y" }));
    const link = createElement(FolderLink, { first, className: "all" }, "All");
    const draw = async (screen: ReactElement) => {
      page.render(createElement(NotebookChoicesProvider, null, screen));
      await settle();
    };
    const show = async (path: string) => {
      const props = { path: `tasks/LK-214/${path}`, size: "compact", now: NOW } as const;
      await draw(createElement(NotebookFileScreen, props));
      return document.querySelectorAll(".reader-files-over .folder-row").length;
    };
    const ask = async () => {
      await draw(link);
      act(() => page.element.querySelector<HTMLElement>(".all")?.click());
    };
    expect(await show("a.txt")).toBe(0);
    await ask();
    expect(window.location.pathname).toBe("/notebook/tasks/LK-214/a.txt");
    expect([await show("b.txt"), await show("a.txt")]).toEqual([0, 2]);
    await draw(link);
    expect(await show("a.txt")).toBe(0);

    // The name isn't drawn as a button where the list is beside the file.
    const wide = document.createElement("style");
    wide.textContent = ".reader-choice { display: none; }";
    document.head.append(wide);
    await ask();
    expect(await show("a.txt")).toBe(0);
    wide.remove();
    await draw(link);
    expect(await show("a.txt")).toBe(0);
  });

  it("draws Markdown with its outline, and any other file as its text", async () => {
    const files = [fileAt("plan.md"), fileAt("page.xml")];
    const text = "# One\n\n## Two\n";
    const answer = shelving(files, { "plan.md": text, "page.xml": "<b>x</b>" });
    const page = await reader("plan.md", answer);
    expect(page.texts(".md h2, .md h3")).toEqual(["One", "Two"]);
    expect(page.texts(".reader-outline button")).toEqual(["One", "Two"]);
    unmount();
    const xml = await reader("page.xml", answer);
    expect(xml.texts(".reader-text")).toEqual(["<b>x</b>"]);
    expect(xml.element.querySelector("b")).toBeNull();
  });

  it("takes a file for a picture by what it holds, not by its name", async () => {
    const png = new Blob([Uint8Array.of(0x89), "PNG\r\n", Uint8Array.of(0x1a), "\n"]);
    const files = [fileAt("a.html"), fileAt("b.png")];
    const answer = shelving(files, { "a.html": png, "b.png": "<b>x</b>" });
    vi.stubGlobal("Image", Loaded);
    const picture = await reader("a.html", answer);
    expect(picture.element.querySelector(".reader-picture img")?.getAttribute("alt")).toBe(
      "a.html",
    );
    expect(picture.element.querySelector("iframe, .reader-text")).toBeNull();
    unmount();
    const text = await reader("b.png", answer);
    expect([text.texts(".reader-text"), text.element.querySelector("img")]).toEqual([
      ["<b>x</b>"],
      null,
    ]);
  });

  it("goes to a heading its Markdown links to, however the link writes it", async () => {
    const text = "# Café\n\n[a](#caf%C3%A9) [b](#café) [c](#tea)\n";
    const { element, texts } = await reader("a.md", shelving([fileAt("a.md")], { "a.md": text }));
    expect(texts(".md-link")).toEqual(["a", "b"]);
    await press("a");
    expect(document.activeElement).toBe(element.querySelector(".md h2"));
  });

  it("draws HTML in a frame that may do nothing, and as its text when asked", async () => {
    const answer = shelving([fileAt("page.html")], { "page.html": "<b>x</b><script>y</script>" });
    const { element, texts } = await reader("page.html", answer);
    const frame = () => element.querySelector("iframe");
    expect(frame()?.getAttribute("sandbox")).toBe("allow-popups allow-popups-to-escape-sandbox");
    expect(frame()?.getAttribute("srcdoc")).toContain("<b>x</b>");
    expect(frame()?.getAttribute("srcdoc")).not.toContain("script>");
    expect([element.querySelector("b"), texts(".reader-text")]).toEqual([null, []]);
    await press("Show as text");
    expect([frame(), texts(".reader-text")]).toEqual([null, ["<b>x</b><script>y</script>"]]);
    await press("Show as a page");
    expect(frame()).not.toBeNull();
  });

  it("draws HTML written to again in a frame of its own, with what went wrong above it", async () => {
    let answer: (path: string) => unknown = shelving([fileAt("a.html")], { "a.html": "one" });
    const { element, fake } = await reader("a.html", (path) => answer(path));
    const frame = () => element.querySelector("iframe");
    const first = frame();
    answer = shelving([fileAt("a.html", { modifiedAt: ago(60) })], { "a.html": "two" });
    act(() => fake.up());
    await settle();
    expect(frame()?.getAttribute("srcdoc")).toContain("two");
    expect(frame()).not.toBe(first);
    const refused = Promise.reject(new Error("no answer"));
    refused.catch(() => undefined);
    answer = () => refused;
    act(() => fake.up());
    await settle();
    const drawn = [
      ...element.querySelectorAll(".bz-scroll-pane iframe, .bz-scroll-pane [role=alert]"),
    ];
    expect(drawn.map((one) => one.textContent)).toEqual(["Couldn't list the files: no answer", ""]);
  });

  it("shows the pictures of other folders in a page of either kind, and says of one that isn't there", async () => {
    vi.stubGlobal("Image", Loaded);
    const theirs = fileAt("shot.png", { address: "tasks/LK-9/shot.png" });
    const own = shelving([fileAt("a.html"), fileAt("b.md")], {
      "a.html": '<img src="../LK-9/shot.png"><img src="../LK-9/gone.png">',
      "b.md": "![Theirs](../LK-9/shot.png)\n\n![Gone](../LK-9/gone.png)\n",
    });
    const other = shelving([theirs], { "shot.png": new Blob(["GIF89a"], { type: "image/gif" }) });
    const answer = eitherFolder("/LK-9/", other, own);
    const html = await reader("a.html", answer);
    await vi.waitFor(async () => {
      await settle();
      expect(html.element.querySelector("iframe")?.getAttribute("srcdoc")).toContain(
        '<img src="data:image/gif;base64,R0lGODlh"><img src="data:,">',
      );
    });
    expect(html.texts(".reader-waits")).toEqual(["1 picture isn't shown."]);
    expect(html.asked()).toEqual([
      "/v1/files/tasks/LK-214/a.html",
      "/v1/files/tasks/LK-9/shot.png",
    ]);
    unmount();
    const markdown = await reader("b.md", answer);
    await settle();
    expect(markdown.element.querySelectorAll(".md img, .md canvas")).toHaveLength(1);
    expect(markdown.texts(".md-picture")).toEqual(["Picture: Gone (in another folder)"]);
  });

  it("keeps a page that asks for decisions as it is while files are added beside it", async () => {
    const texts = { "a.html": ASKING, "b.txt": "b" };
    let files = [fileAt("a.html")];
    const answer = eitherFolder("/notebook-decisions/", decisions, (path) =>
      shelving(files, texts)(path),
    );
    const { element, fake } = await reader("a.html", answer);
    await settle();
    const before = element.querySelector("iframe");
    files = [fileAt("a.html"), fileAt("b.txt")];
    act(() => fake.up());
    await settle();
    const names = [...element.querySelectorAll(".page-tree-name")];
    expect(before?.getAttribute("srcdoc")).toContain(">1</a>");
    expect(names.map((one) => one.textContent)).toContain("b.txt");
    expect(element.querySelector("iframe")).toBe(before);
  });

  it("says that what a page asks couldn't be read, over the page", async () => {
    const own = shelving([fileAt("a.html")], { "a.html": ASKING });
    const { element, texts } = await reader("a.html", eitherFolder("-decisions/", fail, own));
    await settle();
    expect(texts(".reader-said")).toEqual([
      "This page asks you to decide something, but that couldn't be read: no answer came",
    ]);
    expect(element.querySelectorAll("iframe, .answers-bar")).toHaveLength(1);
  });
});

const pressCtrlF = () =>
  act(
    () => void window.dispatchEvent(new KeyboardEvent("keydown", { code: "KeyF", ctrlKey: true })),
  );

/** The desktop app, which waits for the page to ask for its search, and what it was told. */
function searching() {
  const told: Told["is"][] = [];
  const stop = followFinds();
  const wait = () => {
    const detail = { is: "wait", tell: ({ is }: Told) => void told.push(is) };
    act(() => void window.dispatchEvent(new CustomEvent(FIND_EVENT, { detail })));
  };
  return { told, stop, wait };
}

describe("finding words in a file, in the desktop app", () => {
  it("asks the app for its search of the file on Ctrl+F, and ends that as the file goes", async () => {
    const { told, stop, wait } = searching();
    await reader("plan.md", shelving([fileAt("plan.md")], { "plan.md": "# The plan" }));
    pressCtrlF();
    const before = [...told];
    wait();
    pressCtrlF();
    wait();
    unmount();
    stop();
    expect([before, told]).toEqual([[], ["open", "gone"]]);
  });

  it.each([
    ["its folder", "/v1/notebook/"],
    ["the file", "/v1/files/"],
  ])(
    "asks for it once the file is there, where Ctrl+F was pressed as %s was read",
    async (_what, held) => {
      const { told, stop, wait } = searching();
      const own = shelving([fileAt("plan.md")], { "plan.md": "# The plan" });
      const read = Promise.withResolvers<void>();
      const later = (path: string) => read.promise.then(() => own(path));
      await reader("plan.md", eitherFolder(held, later, own));
      wait();
      pressCtrlF();
      const before = [...told];
      read.resolve();
      await settle();
      expect([before, told]).toEqual([[], ["open"]]);
      stop();
    },
  );
});
