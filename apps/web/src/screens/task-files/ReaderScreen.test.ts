// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { framed } from "../../shell/frame.fixture.ts";
import { FrameContext } from "../../shell/frame.ts";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { NOW, ago } from "../fleet/fleet.fixture.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { press, settle } from "../tasks/forms.fixture.ts";
import { readTask, taskBody } from "../tasks/tasks.fixture.ts";
import { ReaderScreen } from "./ReaderScreen.tsx";
import { fileAt, holding } from "./task-files.fixture.ts";

const { mount, unmount } = mounted();
afterEach(() => {
  unmount();
  vi.unstubAllGlobals();
});

/** An image the browser has read as soon as it is asked for. */
class Loaded extends Image {
  constructor() {
    super();
    queueMicrotask(() => act(() => void this.dispatchEvent(new Event("load"))));
  }
}

const ID = wireId("task", 1);
const MB = 1024 * 1024;

/** The reader at `path`, over a folder that `answer` answers for. */
async function reader(path: string, answer: (path: string) => unknown) {
  const page = mount(answer);
  const frame = framed();
  const screen = createElement(ReaderScreen, { id: ID, path, now: NOW });
  page.render(createElement(FrameContext, { value: frame.ways }, screen));
  await settle();
  const texts = (selector: string) =>
    [...page.element.querySelectorAll(selector)].map((e) => e.textContent);
  const asked = () => page.fake.sent.flatMap((sent) => (sent.type === "file" ? [sent.path] : []));
  const sub = page.fake.sent.flatMap((sent) => (sent.type === "open" ? [sent.sub] : []))[0] ?? 0;
  return { ...page, texts, asked, sub, dropped: frame.dropped };
}

describe("ReaderScreen", () => {
  it("opens the file at the address the task's list gives it", async () => {
    const odd = fileAt("a b/100%.txt", { address: "projects/lark/tasks/LK-214/a%20b/100%25.txt" });
    const answer = holding([odd], { [odd.path]: "hello" });
    const { texts, asked, dropped } = await reader("a b/100%.txt", answer);
    expect(asked()).toEqual(["/v1/files/projects/lark/tasks/LK-214/a%20b/100%25.txt"]);
    expect(texts("h1, .reader-text")).toEqual(["a b/100%.txt", "hello"]);
    expect(dropped()).toBe(0);
  });

  it.each(["../../secret.txt", "tasks/LK-9/plan.md", "Plan.md", "%70lan.md"])(
    "asks for nothing at an address the list doesn't name: %s",
    async (path) => {
      const { texts, asked, element, dropped } = await reader(path, holding([fileAt("plan.md")]));
      expect(asked()).toEqual([]);
      expect(texts(".empty-state-title")).toEqual(["There's no such file in the task's folder."]);
      expect(element.querySelector("a")?.getAttribute("href")).toBe(`/tasks/${ID}`);
      expect(dropped()).toBe(1);
    },
  );

  it("says so of a file that is too large, without asking for it, and of one that grew so since", async () => {
    const large = fileAt("a.log", { bytes: 10 * MB + 1 });
    const grown = fileAt("b.log", { bytes: MB });
    const answer = holding([large, grown], { "b.log": "x".repeat(MB + 1) });
    const first = await reader("a.log", answer);
    expect([first.asked(), first.texts(".reader-said")]).toEqual([
      [],
      ["It is too large to show here: 1 MB is the most, or 10 MB for a picture."],
    ]);
    unmount();
    const second = await reader("b.log", answer);
    expect(second.texts(".reader-said")[0]).toContain("It is too large to show here");
    expect(second.texts(".reader-text")).toEqual([]);
  });

  it("doesn't say there is no such file where the list may not be whole", async () => {
    const { texts } = await reader("z.txt", holding([fileAt("plan.md")], {}, true));
    expect(texts(".empty-state-title")).toEqual([
      "The file isn't among those listed, and there may be more than these.",
    ]);
  });

  it("says a file is neither text nor a picture, is empty, or can't be read, in the daemon's words", async () => {
    const files = ["a.png", "b.txt", "c.txt"].map((path) => fileAt(path));
    const refused = Promise.reject(new Error("someone else could change it"));
    refused.catch(() => undefined);
    const answer = holding(files, { "a.png": "PNG\0", "b.txt": "", "c.txt": refused });
    const said: unknown[] = [];
    for (const { path } of files) {
      const { texts } = await reader(path, answer);
      said.push(texts(".reader-said"));
      unmount();
    }
    expect(said).toEqual([
      ["It is neither text nor a kind of picture that can be shown here."],
      ["The file is empty."],
      ["Can't read the file: someone else could change it"],
    ]);
  });

  it("offers the task's other files by its name, where there are any", async () => {
    const answer = holding([fileAt("a/b.txt"), fileAt("c.txt")], { "a/b.txt": "x" });
    const { element } = await reader("a/b.txt", answer);
    const button = element.querySelector("h1 button");
    expect(button?.getAttribute("aria-label")).toBe("a/b.txt, choose another file");
    expect(element.querySelector("article")?.getAttribute("aria-label")).toBe("a/b.txt");
    act(() => void button?.dispatchEvent(new MouseEvent("click", { bubbles: true })));
    expect(button?.getAttribute("aria-expanded")).toBe("true");
    unmount();
    const alone = await reader("a.txt", holding([fileAt("a.txt")], { "a.txt": "x" }));
    expect([alone.texts("h1"), alone.element.querySelector("h1 button")]).toEqual([
      ["a.txt"],
      null,
    ]);
  });

  it("draws Markdown with its outline, and any other file as its text", async () => {
    const files = [fileAt("plan.md"), fileAt("page.xml")];
    const text = "# One\n\n## Two\n";
    const answer = holding(files, { "plan.md": text, "page.xml": "<b>x</b>" });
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
    const answer = holding(files, { "a.html": png, "b.png": "<b>x</b>" });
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
    const { element, texts } = await reader("a.md", holding([fileAt("a.md")], { "a.md": text }));
    expect(texts(".md-link")).toEqual(["a", "b"]);
    await press("a");
    expect(document.activeElement).toBe(element.querySelector(".md h2"));
  });

  it("draws HTML in a frame that may do nothing, and as its text when asked", async () => {
    const answer = holding([fileAt("page.html")], { "page.html": "<b>x</b><script>y</script>" });
    const { element, texts } = await reader("page.html", answer);
    const frame = () => element.querySelector("iframe");
    expect(frame()?.getAttribute("sandbox")).toBe("");
    expect(frame()?.getAttribute("srcdoc")).toContain("<b>x</b>");
    expect(frame()?.getAttribute("srcdoc")).not.toContain("script>");
    expect([element.querySelector("b"), texts(".reader-text")]).toEqual([null, []]);
    await press("Show as text");
    expect([frame(), texts(".reader-text")]).toEqual([null, ["<b>x</b><script>y</script>"]]);
    await press("Show as a page");
    expect(frame()).not.toBeNull();
  });

  it("draws HTML written to again in a frame of its own, with what went wrong above it", async () => {
    let answer: (path: string) => unknown = holding([fileAt("a.html")], { "a.html": "one" });
    const { element, fake } = await reader("a.html", (path) => answer(path));
    const frame = () => element.querySelector("iframe");
    const first = frame();
    answer = holding([fileAt("a.html", { modifiedAt: ago(60) })], { "a.html": "two" });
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
    expect(drawn.map((one) => one.textContent)).toEqual([
      "Can't list the task's files: no answer",
      "",
    ]);
  });

  it("says there is no such task at an address of none", async () => {
    const { fake, sub, texts } = await reader("plan.md", holding([fileAt("plan.md")]));
    act(() => fake.gone(sub, "not_found"));
    expect(texts(".empty-state-title")).toEqual(["There's no such task."]);
  });

  it("goes from the task's long id in its address to the short one, with no step back to it", async () => {
    window.history.replaceState(null, "", `/tasks/${ID}/files/files/a%20b.txt`);
    const steps = window.history.length;
    const { fake, sub } = await reader("files/a b.txt", holding([fileAt("files/a b.txt")]));
    act(() => fake.view(sub, taskBody(readTask({ card: { shortId: "LK-214" } }))));
    expect([window.location.pathname, window.history.length - steps]).toEqual([
      "/tasks/LK-214/files/files/a%20b.txt",
      0,
    ]);
  });

  it("names the task once it can be read, by its short id and its title", async () => {
    const { fake, sub, texts } = await reader(
      "a.txt",
      holding([fileAt("a.txt")], { "a.txt": "x" }),
    );
    const task = readTask({ card: { shortId: "LK-214", title: "Keep the cart" } });
    act(() => fake.view(sub, taskBody(task)));
    expect(texts(".reader-title p")).toEqual(["LK-214 Keep the cart2.1 KB · written 1h ago"]);
  });
});
