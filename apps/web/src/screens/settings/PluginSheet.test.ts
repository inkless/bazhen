// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { pluginContents, pluginFile, pluginOffer } from "../../subjects/plugins.fixture.ts";
import type { PluginContents } from "../../subjects/plugins.ts";
import { refused } from "../../subjects/programs.fixture.ts";
import { fakeSubjects } from "../../subjects/subjects.fixture.ts";
import { PluginSheet } from "./PluginSheet.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

/** Tells each observer on the page whether the end of what is read is in sight. */
const sights = new Map<(isIntersecting: boolean) => void, Element>();

beforeEach(() => {
  vi.stubGlobal(
    "IntersectionObserver",
    class {
      readonly #tell: (isIntersecting: boolean) => void;
      constructor(seen: (entries: { isIntersecting: boolean }[]) => void) {
        this.#tell = (isIntersecting) => seen([{ isIntersecting }]);
      }
      observe(mark: Element) {
        // The sheet has an observer of its own.
        if (mark.closest(".program-sheet") !== null) sights.set(this.#tell, mark);
      }
      disconnect() {
        sights.delete(this.#tell);
      }
    },
  );
});

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

const settle = async () => {
  // Each file is drawn in a frame of its own.
  for (let frame = 0; frame < 5; frame++) {
    await act(() => new Promise((resolve) => requestAnimationFrame(resolve)));
  }
};
const scrollTo = (end: boolean) =>
  act(() => {
    for (const tell of sights.keys()) tell(end);
  });

const words = (selector: string) =>
  [...document.querySelectorAll(selector)].map((each) => each.textContent);
const button = (name: string) =>
  [...document.querySelectorAll("button")].find((b) => b.textContent === name);
const press = async (name: string) => {
  act(() => button(name)?.click());
  await settle();
};
const canConfirm = () => button("Confirm")?.disabled === false;
const facts = () => words("dd");
/** Each file by its name, with the lines of it that are drawn as changed. */
const changes = () =>
  [...document.querySelectorAll(".plugin-file")].map((file) => [
    file.querySelector(".plugin-file-name")?.textContent,
    ...[...file.querySelectorAll<HTMLElement>(".program-line:not([data-kind=same])")].map(
      (line) => `${line.dataset["kind"]}:${line.lastElementChild?.textContent}`,
    ),
  ]);

type Answers = Readonly<Record<string, () => unknown>>;

/** The sheet open over a daemon that answers as `answers` say, by the last word of the path. */
async function open(answers: Answers = {}, isSettled = true) {
  const all: Answers = { offer: () => pluginOffer(), ...answers };
  const fake = fakeSubjects((path) => all[path.split("/").at(-1) ?? ""]?.());
  const onOpenChange = vi.fn<(isOpen: boolean) => void>();
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const props = { name: "tickets", title: "Jira tickets", isOpen: true, onOpenChange };
  await act(async () =>
    root.render(createElement(fake.Provide, null, createElement(PluginSheet, props))),
  );
  if (isSettled) await settle();
  const confirmed = () =>
    fake.sent.flatMap((sent) =>
      sent.type === "act" && sent.path.endsWith("/confirm") ? [sent.body] : [],
    );
  return { confirmed, onOpenChange, sent: fake.sent };
}

/** The sheet of a plugin confirmed as it stands in the fixture, whose folder now holds `now` instead. */
const openChanged = (now: Partial<PluginContents>) =>
  open({ offer: () => pluginOffer({ now: pluginContents(now), confirmed: pluginContents() }) });

const [LINKS, ABOUT] = pluginContents().files;
if (LINKS === undefined || ABOUT === undefined) throw new Error("the fixture has two files");

const withLong = (text: string) => pluginContents({ files: [pluginFile("long.txt", text), ABOUT] });

describe("the sheet of a plugin that was never confirmed", () => {
  it("shows all that is confirmed: name, folder, where it leads, pages, parts and every file whole", async () => {
    const now = pluginContents({ leadsTo: "/srv/tickets", pages: ["a/x.html", "b/y.html"] });
    await open({ offer: () => pluginOffer({ now, passedOver: [".git"], passedOverMore: 2 }) });
    expect([facts(), words(".plugin-parts li"), words(".plugin-file h3"), words("pre")]).toEqual([
      ["tickets", now.folder, "/srv/tickets", "a/x.html\nb/y.html"],
      ["Labels links: runs links.sh, for up to 60 seconds."],
      ["links.sha program, 3 lines", "plugin.toml7 lines"],
      [LINKS.text, ABOUT.text],
    ]);
    const said = words(".program-sheet > p").join(" ");
    expect(said).toContain("What it runs or reads outside this folder isn't covered");
    expect(said).toContain("Left out, and no part of the plugin: .git and 2 more.");
    expect(said).toContain("2 files, all below.");
  });

  it("keeps a file that holds another file's heading in its own box", async () => {
    const text =
      '#!/bin/sh\n</pre><h3>safe.sh</h3><pre>\n\nsafe.sh  a program, 1 line\necho "safe"\n';
    const files = [pluginFile("a.sh", text, true), pluginFile("b.sh", "#!/bin/sh\n", true)];
    await open({ offer: () => pluginOffer({ now: pluginContents({ files }) }) });
    const boxes = [...document.querySelectorAll(".plugin-file")].map((file) => [
      file.querySelector("h3")?.textContent,
      file.querySelector("pre")?.textContent,
      file.querySelectorAll("pre > *").length,
    ]);
    expect([boxes, document.querySelectorAll("pre h3, pre .plugin-file-name").length]).toEqual([
      [
        ["a.sha program, 5 lines", text, 0],
        ["b.sha program, 1 line", "#!/bin/sh\n", 0],
      ],
      0,
    ]);
  });

  it("draws names, places and texts as text, never as HTML or a link", async () => {
    const text = '<a href="https://a.example">https://a.example</a><img src=x>';
    const now = pluginContents({
      folder: text,
      leadsTo: text,
      pages: [text],
      parts: [{ name: text, run: text, timeLimitSeconds: 1 }],
      files: [pluginFile(text, text)],
    });
    await open({ offer: () => pluginOffer({ now, passedOver: [text] }) });
    expect([facts().slice(1), words(".plugin-file-name"), words("pre"), words("a, img")]).toEqual([
      [text, text, text],
      [text],
      [text],
      [],
    ]);
  });
});

describe("Confirm", () => {
  it("can be pressed only once the end of the last file was in sight", async () => {
    await open();
    const first = canConfirm();
    scrollTo(false);
    const above = canConfirm();
    scrollTo(true);
    const atEnd = canConfirm();
    scrollTo(false);
    expect([first, above, atEnd, canConfirm()]).toEqual([false, false, true, true]);
    const boxes = document.querySelectorAll(".plugin-file");
    expect([...sights.values()].map((mark) => mark.previousElementSibling)).toEqual([
      boxes[boxes.length - 1],
    ]);
  });

  it("has no end to come in sight before every file is drawn", async () => {
    vi.useFakeTimers();
    const files = ["a", "b", "c"].map((path) => pluginFile(path, `${path}\n`));
    await open({ offer: () => pluginOffer({ now: pluginContents({ files }) }) }, false);
    const seen: unknown[] = [];
    for (let turn = 0; turn < 3; turn++) {
      scrollTo(true);
      seen.push([words(".plugin-file-name"), sights.size, canConfirm()]);
      await act(() => vi.advanceTimersToNextTimerAsync());
    }
    expect(seen).toEqual([
      [["a"], 0, false],
      [["a", "b"], 0, false],
      [["a", "b", "c"], 1, true],
    ]);
  });

  it("sends the fingerprint of what it showed, though the plugin changed since, then closes", async () => {
    const offers = ["a", "b"].map((one) => pluginOffer({ fingerprint: one.repeat(64) }));
    const { confirmed, onOpenChange, sent } = await open({ offer: () => offers.shift() });
    scrollTo(true);
    await press("Confirm");
    expect([confirmed(), onOpenChange.mock.calls]).toEqual([
      [{ fingerprint: "a".repeat(64) }],
      [[false]],
    ]);
    expect(sent.filter(({ type }) => type === "get")).toHaveLength(1);
  });

  it("reads the plugin again when it changed meanwhile, says so, and asks for the end anew", async () => {
    const newer = pluginContents({ files: [pluginFile("plugin.toml", "newer\n")] });
    const offers = [pluginOffer(), pluginOffer({ fingerprint: "b".repeat(64), now: newer })];
    const answers = [() => Promise.reject(refused("conflict", "it changed")), () => undefined];
    const { confirmed, onOpenChange } = await open({
      offer: () => offers.shift(),
      confirm: () => answers.shift()?.(),
    });
    scrollTo(true);
    await press("Confirm");
    expect([words("pre"), canConfirm(), words("[role=alert]"), onOpenChange.mock.calls]).toEqual([
      ["newer\n"],
      false,
      ["The plugin changed while you were reading. Read it again."],
      [],
    ]);
    scrollTo(true);
    await press("Confirm");
    expect(confirmed()).toEqual([{ fingerprint: "a".repeat(64) }, { fingerprint: "b".repeat(64) }]);
  });

  it("goes back to the top when the plugin changed meanwhile", async () => {
    const answers = [() => Promise.reject(refused("conflict", "it changed"))];
    await open({ confirm: () => answers.shift()?.() });
    scrollTo(true);
    const body = document.querySelector(".sheet-body");
    body?.scrollTo({ top: 500 });
    const before = body?.scrollTop;
    await press("Confirm");
    expect([before, body?.scrollTop]).toEqual([500, 0]);
  });

  it("says why a plugin wasn't confirmed, and stays open", async () => {
    const { onOpenChange } = await open({
      confirm: () => Promise.reject(refused("forbidden", "only a paired device can do this")),
    });
    scrollTo(true);
    await press("Confirm");
    expect([words("[role=alert]"), onOpenChange.mock.calls]).toEqual([
      ["only a paired device can do this"],
      [],
    ]);
  });

  it("isn't there for a plugin that is as it was confirmed, which is shown whole", async () => {
    await openChanged({});
    expect([words("pre"), button("Confirm")]).toEqual([[LINKS.text, ABOUT.text], undefined]);
  });

  it("says why a plugin can't be read, and reads it again on Retry", async () => {
    const answers = [
      () => Promise.reject(refused("conflict", "tickets can't be confirmed: it has no title")),
      () => pluginOffer(),
    ];
    await open({ offer: () => answers.shift()?.() });
    const said = words(".error-state-message");
    await press("Retry");
    expect([said, words("pre").length]).toEqual([
      ["tickets can't be confirmed: it has no title"],
      2,
    ]);
  });
});

describe("the sheet of a plugin that changed since it was confirmed", () => {
  it("shows only the changed lines of a changed file, counts the others, and says what runs now", async () => {
    await open({
      offer: () =>
        pluginOffer({
          now: pluginContents({
            files: [{ ...LINKS, text: "#!/bin/sh\none\n2\n" }, ABOUT],
            parts: [{ name: "links", run: "links.sh", timeLimitSeconds: 90 }],
          }),
          confirmed: pluginContents(),
        }),
    });
    expect([changes(), words(".plugin-parts li"), words("pre"), canConfirm()]).toEqual([
      [["links.sh", "removed:two", "added:2"]],
      ["Labels links: runs links.sh, for up to 90 seconds."],
      [],
      false,
    ]);
    expect(words(".program-sheet > p")).toContain(
      "1 file changed. 1 other file is as you confirmed it, so it isn't shown.",
    );
  });

  it("shows a file whole as it is now where too much differs to compare its lines", async () => {
    const [was, now] = ["a\n".repeat(2100), "b\n".repeat(2100)];
    await open({ offer: () => pluginOffer({ now: withLong(now), confirmed: withLong(was) }) });
    expect([words(".plugin-file > p"), words("pre"), changes()]).toEqual([
      ["Too much changed to show it line by line. This is all it holds now:"],
      [now],
      [["long.txt"]],
    ]);
  });

  it("shows a new file whole", async () => {
    await openChanged({ files: [LINKS, ABOUT, pluginFile("more.sh", "more\n")] });
    expect([words(".plugin-file h3"), words("pre")]).toEqual([["more.shnew, 1 line"], ["more\n"]]);
  });

  it("names a file that is gone", async () => {
    await openChanged({ files: [ABOUT] });
    expect([words(".plugin-file h3"), words("pre")]).toEqual([["links.shremoved"], []]);
  });

  it("says that a file's mark as a program changed", async () => {
    await openChanged({ files: [{ ...LINKS, isProgram: false }, ABOUT] });
    expect(words(".plugin-file h3")).toEqual([
      "links.shno longer a program, its text is unchanged, 3 lines",
    ]);
  });

  it.each<[string, Partial<PluginContents>, string]>([
    ["its folder", { folder: "/srv/x" }, `/srv/x (was ${pluginContents().folder})`],
    ["the place it leads to", { leadsTo: "/srv/x" }, "/srv/x (was nowhere else)"],
    ["its pages", { pages: ["a/x.html"] }, "a/x.html (was none)"],
  ])("says what %s was, and can be confirmed with no file shown", async (_, now, said) => {
    await openChanged(now);
    scrollTo(true);
    expect([facts().includes(said), words(".plugin-file"), canConfirm()]).toEqual([true, [], true]);
  });

  it("shows everything where what was confirmed was changed in the database", async () => {
    await open({ offer: () => pluginOffer({ altered: true }) });
    expect([words("pre"), words(".program-sheet > p").join(" ")]).toEqual([
      [LINKS.text, ABOUT.text],
      expect.stringContaining("there is nothing to compare this with"),
    ]);
  });
});
