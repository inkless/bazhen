import { describe, expect, it } from "vitest";
import { type Bazhen, opening } from "./opening.ts";
import type { Stage } from "./setup-page.ts";
import type { Started } from "./starting.ts";

const SOCKET = "/run/bazhen.sock";
const RUNS: Started = { kind: "runs", socket: SOCKET, warning: null };
const failed = (why: string): Started => ({ kind: "failed", why });

/** An app beside a computer as `here` says, whose starts come to `comes`, one after the other. */
function setup(here: Partial<Bazhen> = {}, ...comes: Started[]) {
  const did: string[] = [];
  const shown: Stage[] = [];
  const ran: string[] = [];
  const opener = opening({
    installed: () => null,
    carries: () => false,
    name: () => "free",
    setUp: (isLinked) => {
      did.push(isLinked ? "set up with the command" : "set up");
      return Promise.resolve("/put/bazhen");
    },
    whyNot: String,
    start: (bazhen) => {
      did.push(`start ${bazhen}`);
      return Promise.resolve(comes.shift() ?? RUNS);
    },
    ...here,
    show: (stage) => shown.push(stage),
    runs: (socket) => ran.push(socket),
  });
  return { opener, did, shown, ran, kinds: () => shown.map(({ kind }) => kind) };
}
/** Has all that is on its way come. */
const settled = () => new Promise((resolve) => setTimeout(resolve, 0));
const startsSaying: Bazhen["start"] = (_bazhen, says) => {
  says("it waits");
  return Promise.resolve(RUNS);
};
const INSTALLED = { installed: () => "/own/bazhen" };
const CARRIES = { carries: () => true };

describe("an app that is opened where nothing answers", () => {
  it("starts its own install, and goes by the socket that start names", async () => {
    const { opener, did, ran, kinds } = setup({ ...INSTALLED, ...CARRIES });
    opener.absent();
    const held = opener.isHeld();
    await settled();
    expect([did, ran, kinds()]).toEqual([["start /own/bazhen"], [SOCKET], ["starting"]]);
    expect([held, opener.isHeld()]).toEqual([true, false]);
  });

  it("offers to set Bazhen up where it isn't, and does so once that is pressed", async () => {
    const { opener, did, ran, shown, kinds } = setup(CARRIES);
    opener.absent();
    await settled();
    const before = [...did];
    opener.pressed("set-up-linked");
    await settled();
    expect(shown[0]).toEqual({ kind: "nothing", name: "free", isLinked: true });
    expect([before, did]).toEqual([[], ["set up with the command", "start /put/bazhen"]]);
    expect([kinds().slice(1), ran]).toEqual([["setting-up", "starting"], [SOCKET]]);
  });

  it("leaves the command out where the box is empty", async () => {
    const { opener, did } = setup(CARRIES);
    opener.absent();
    opener.pressed("set-up");
    await settled();
    expect(did[0]).toBe("set up");
  });

  it("only says so where it has no programs, there or with it", async () => {
    const { opener, did, shown } = setup();
    opener.absent();
    opener.pressed("start");
    opener.pressed("set-up");
    await settled();
    expect([did, shown]).toEqual([[], [{ kind: "none" }]]);
  });
});

describe("an app that is open as its Bazhen goes away", () => {
  it("starts none by itself, and starts one as the person presses for it", async () => {
    const { opener, did, kinds } = setup(INSTALLED);
    opener.answered();
    opener.absent();
    await settled();
    expect([did, kinds()]).toEqual([[], ["gone"]]);
    opener.pressed("start");
    await settled();
    expect(did).toEqual(["start /own/bazhen"]);
  });

  it("starts none by itself the second time it goes, when it had started the first", async () => {
    const { opener, did } = setup(INSTALLED);
    opener.absent();
    await settled();
    opener.absent();
    await settled();
    expect(did).toHaveLength(1);
  });

  it("offers no button where it could start nothing", () => {
    const { opener, kinds } = setup();
    opener.answered();
    opener.absent();
    expect(kinds()).toEqual(["none"]);
  });
});

describe("a start that fails", () => {
  it("is tried once more, with its reason shown, and then opens the Bazhen that runs", async () => {
    const { opener, shown, ran } = setup(INSTALLED, failed("another start came first"));
    opener.absent();
    await settled();
    expect(shown).toEqual([
      { kind: "starting", said: "", before: null },
      { kind: "starting", said: "", before: "another start came first" },
    ]);
    expect(ran).toEqual([SOCKET]);
  });

  it("twice says why the second did, and starts again only as the person presses", async () => {
    const { opener, did, shown } = setup(INSTALLED, failed("first"), failed("second"));
    opener.absent();
    await settled();
    expect(shown.at(-1)).toEqual({ kind: "failed", why: "second" });
    expect([did.length, opener.isHeld()]).toEqual([2, false]);
    opener.pressed("start");
    await settled();
    expect(did).toHaveLength(3);
  });

  it("shows what the start says as it says it", async () => {
    const { opener, shown } = setup({ ...INSTALLED, start: startsSaying });
    opener.absent();
    await settled();
    expect(shown.at(-1)).toEqual({ kind: "starting", said: "it waits", before: null });
  });
});

describe("a start that has something to tell", () => {
  it("is read before Bazhen is opened", async () => {
    const warned: Started = { kind: "runs", socket: SOCKET, warning: "no answer" };
    const { opener, shown, ran } = setup(INSTALLED, warned);
    opener.absent();
    await settled();
    const before = [shown.at(-1), opener.isHeld(), [...ran]];
    opener.pressed("open");
    expect(before).toEqual([{ kind: "warned", warning: "no answer" }, true, []]);
    expect([ran, opener.isHeld()]).toEqual([[SOCKET], false]);
  });
});

describe("a page whose process ends", () => {
  it("is shown again while it is held, and is what is pressed in then", async () => {
    const warned: Started = { kind: "runs", socket: SOCKET, warning: "no answer" };
    const { opener, shown, ran } = setup(INSTALLED, warned);
    opener.absent();
    await settled();
    const count = shown.length;
    const isShown = opener.showsAgain();
    expect([isShown, shown.slice(count)]).toEqual([
      true,
      [{ kind: "warned", warning: "no answer" }],
    ]);
    opener.pressed("open");
    expect(ran).toEqual([SOCKET]);
  });

  it("isn't where nothing is held", async () => {
    const { opener, shown } = setup(INSTALLED);
    opener.absent();
    await settled();
    expect([opener.showsAgain(), shown]).toEqual([
      false,
      [{ kind: "starting", said: "", before: null }],
    ]);
  });
});

describe("a set-up that fails", () => {
  it("says why, with the box as it was, and is tried again from there", async () => {
    const tries: boolean[] = [];
    const setUp = (isLinked: boolean) => {
      tries.push(isLinked);
      return Promise.reject(new Error("full"));
    };
    const { opener, did, shown } = setup({ ...CARRIES, setUp });
    opener.absent();
    opener.pressed("set-up");
    await settled();
    expect(shown.at(-1)).toEqual({
      kind: "not-set-up",
      why: "Error: full",
      name: "free",
      isLinked: false,
    });
    opener.pressed("set-up-linked");
    await settled();
    expect([tries, did]).toEqual([[false, true], []]);
  });
});

describe("a press", () => {
  it("counts once, and only for what the page shown offers", async () => {
    const { opener, did } = setup(CARRIES);
    opener.absent();
    for (const what of ["start", "open", "set-up", "set-up", "set-up-linked"]) opener.pressed(what);
    await settled();
    expect(did).toEqual(["set up", "start /put/bazhen"]);
  });
});
