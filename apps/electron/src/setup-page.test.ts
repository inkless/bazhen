import { describe, expect, it } from "vitest";
import { noticePage } from "./notice.ts";
import { type Stage, pressOn, stagePage, stageSays } from "./setup-page.ts";

const htmlOf = (url: string) => decodeURIComponent(url.slice(url.indexOf(",") + 1));
const FREE = { is: "ours", isOnPath: true } as const;
const NOTHING = { kind: "nothing", command: FREE, isLinked: true, isSilent: false } as const;
const STAGES: readonly Stage[] = [
  { kind: "none" },
  { kind: "looking" },
  NOTHING,
  { kind: "setting-up" },
  { kind: "not-set-up", why: "it is full", command: FREE, isLinked: false },
  { kind: "starting", said: "", before: null },
  { kind: "failed", why: "it is broken", found: null },
  { kind: "damaged", why: "it is broken" },
  { kind: "damaged-newer", why: "it is broken", version: "0.3.0" },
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
    expect(taken.flat()).toHaveLength(8);
  });

  it("fill the button that goes on, and none that tries again", () => {
    const buttons = STAGES.map((stage) => [
      ...htmlOf(stagePage(stage)).matchAll(/class="button ([^"]*)"[^>]*>([^<]+)/g),
    ]);
    const filled = buttons.flat().filter(([, kinds = ""]) => kinds.split(" ").includes("primary"));
    expect(filled.map(([, , says]) => says)).toEqual([
      "Set up",
      "Set up",
      "Set up again",
      "Get 0.3.0",
      "Open Bazhen",
      "Start Bazhen",
    ]);
  });

  it("say what a program said as it said it, and as nothing but text", () => {
    const why = 'no <a href="bazhen-app:start">\nend';
    const html = htmlOf(stagePage({ kind: "failed", why, found: null }));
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
    const html = htmlOf(stagePage({ ...NOTHING, command: { is: "taken", leads: null } }));
    expect(html).toContain("is there already and stays as it is");
    expect([html.includes("checkbox"), html.includes("set-up-linked")]).toEqual([false, false]);
  });

  it("says where a link of that name leads", () => {
    const command = { is: "taken", leads: "/home/ada/<bazhen>/built/bazhen" } as const;
    expect(htmlOf(stagePage({ ...NOTHING, command }))).toContain(
      "is a link to <code>/home/ada/&#60;bazhen&#62;/built/bazhen</code> and stays as it is.",
    );
  });

  it("says that terminals may not find it, only where they are known not to look there", () => {
    const says = "Your terminals may not look there yet.";
    const isSaid = [true, null, false].map((isOnPath) =>
      htmlOf(stagePage({ ...NOTHING, command: { is: "ours", isOnPath } })).includes(says),
    );
    expect(isSaid).toEqual([false, false, true]);
  });
});

describe("a Bazhen that somebody else put here", () => {
  it("may be there where the login shell gave no answer, which is said", () => {
    const says = "so there may be a Bazhen this app can't see.";
    const isSaid = [false, true].map((isSilent) =>
      htmlOf(stagePage({ ...NOTHING, isSilent })).includes(says),
    );
    expect(isSaid).toEqual([false, true]);
  });

  it("is named beside why it didn't start", () => {
    const page = htmlOf(
      stagePage({ kind: "failed", why: "it is broken", found: "/opt/a&b/bazhen" }),
    );
    expect(page).toContain("<p>The app tried to start <code>/opt/a&#38;b/bazhen</code>.</p>");
  });
});

describe("a damaged install that is newer than what the app brings", () => {
  it("has the address of that version, and nothing to press that would put the older one there", () => {
    const stage = { kind: "damaged-newer", why: "", version: "0.3.0" } as const;
    const html = htmlOf(stagePage(stage));
    expect([...html.matchAll(/href="([^"]+)"/g)].map(([, to]) => to)).toEqual([
      "https://github.com/inkless/bazhen/releases/tag/v0.3.0",
    ]);
  });
});

describe("what the menu says", () => {
  it("is a sentence that is true of each stage", () => {
    expect(STAGES.map(stageSays)).toEqual([
      "Bazhen isn't running on this computer.",
      "Bazhen is looked for on this computer.",
      "Bazhen isn't set up on this computer.",
      "Bazhen is being set up.",
      "Bazhen couldn't be set up.",
      "Bazhen is starting.",
      "Bazhen didn't start.",
      "Bazhen on this computer is damaged.",
      "Bazhen on this computer is damaged.",
      "Bazhen runs, but your login shell gave no answer.",
      "Bazhen isn't running on this computer.",
    ]);
  });
});
