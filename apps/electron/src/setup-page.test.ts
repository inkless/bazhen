import { describe, expect, it } from "vitest";
import { noticePage } from "./notice.ts";
import { type Stage, pressOn, stagePage, stageSays } from "./setup-page.ts";

const htmlOf = (url: string) => decodeURIComponent(url.slice(url.indexOf(",") + 1));
const NOTHING: Stage = { kind: "nothing", name: "free", isLinked: true };
const STAGES: readonly Stage[] = [
  { kind: "none" },
  NOTHING,
  { kind: "setting-up" },
  { kind: "not-set-up", why: "it is full", name: "free", isLinked: false },
  { kind: "starting", said: "", before: null },
  { kind: "failed", why: "it is broken" },
  { kind: "warned", warning: "no answer" },
  { kind: "gone" },
];
const asksOf = (stage: Stage) =>
  [...htmlOf(stagePage(stage)).matchAll(/href="bazhen-app:([^"]+)"/g)].map(([, what]) => what);

describe("the pages before Bazhen's own", () => {
  it("run no script and send nothing", () => {
    for (const stage of STAGES) {
      expect(htmlOf(stagePage(stage))).toContain("default-src 'none'");
      expect(htmlOf(stagePage(stage))).not.toMatch(/<script|<form|\son\w+=/);
    }
  });

  it("offer by their buttons just what is taken of them", () => {
    const all = ["set-up", "set-up-linked", "start", "open"];
    const taken = STAGES.map((stage) => all.filter((what) => pressOn(stage, what) !== null));
    expect(STAGES.map(asksOf)).toEqual(taken);
    expect(taken.flat()).toHaveLength(7);
  });

  it("fill the button that goes on, and none that tries again", () => {
    const buttons = STAGES.map((stage) => [
      ...htmlOf(stagePage(stage)).matchAll(/class="button ([^"]*)"[^>]*>([^<]+)/g),
    ]);
    const filled = buttons.flat().filter(([, kinds = ""]) => kinds.split(" ").includes("primary"));
    expect(filled.map(([, , says]) => says)).toEqual([
      "Set up",
      "Set up",
      "Open Bazhen",
      "Start Bazhen",
    ]);
  });

  it("say what a program said as it said it, and as nothing but text", () => {
    const html = htmlOf(stagePage({ kind: "failed", why: 'no <a href="bazhen-app:start">\nend' }));
    expect(html).toContain("no &#60;a href=&#34;bazhen-app:start&#34;&#62;\nend</pre>");
  });

  it("show the reason of the start before while it is tried once more", () => {
    const html = htmlOf(stagePage({ kind: "starting", said: "it waits", before: "it was held" }));
    expect(html).toMatch(/it was held<\/pre>\s*<p>Trying once more…<\/p>\s*<pre[^>]*>it waits/);
  });

  it("say today's words where the app can start nothing", () => {
    expect(stagePage({ kind: "none" })).toBe(noticePage("absent"));
    expect(htmlOf(stagePage({ kind: "gone" }))).not.toContain("<pre>bazhen start</pre>");
  });

  it("say where computers are added to who asked for that", () => {
    const says = "Computers are added and edited in its Settings.";
    expect([
      htmlOf(stagePage(NOTHING)).includes(says),
      htmlOf(stagePage(NOTHING, true)).includes(says),
    ]).toEqual([false, true]);
  });
});

const box = (isLinked: boolean) =>
  htmlOf(stagePage({ ...NOTHING, isLinked })).includes(`aria-describedby="where" checked>`);

describe("the page where nothing is yet", () => {
  it("says of Bazhen where it goes, and that it stays", () => {
    expect(htmlOf(stagePage(NOTHING))).toContain(
      "<p>Bazhen goes in your own folder and needs no password.\nIt keeps running when this app is closed.</p>",
    );
  });
});

describe("the daily look for updates", () => {
  const says = "Looks for updates once a day. Settings turns it off.";

  it("is said under the button that sets Bazhen up, before it is pressed", () => {
    const html = htmlOf(stagePage(NOTHING));
    expect(html.indexOf(says)).toBeGreaterThan(html.lastIndexOf("</nav>"));
  });
});

describe("the box for the command", () => {
  it("is as it was left", () => {
    expect([box(true), box(false)]).toEqual([true, false]);
  });

  it("isn't there where another program has the name, which is said", () => {
    const html = htmlOf(stagePage({ ...NOTHING, name: "taken" }));
    expect(html).toContain("is there already and stays as it is");
    expect([html.includes("checkbox"), html.includes("set-up-linked")]).toEqual([false, false]);
  });
});

describe("what the menu says", () => {
  it("is a sentence that is true of each stage", () => {
    expect(STAGES.map(stageSays)).toEqual([
      "Bazhen isn't running on this computer.",
      "Bazhen isn't set up on this computer.",
      "Bazhen is being set up.",
      "Bazhen couldn't be set up.",
      "Bazhen is starting.",
      "Bazhen didn't start.",
      "Bazhen runs, but your login shell gave no answer.",
      "Bazhen isn't running on this computer.",
    ]);
  });
});
