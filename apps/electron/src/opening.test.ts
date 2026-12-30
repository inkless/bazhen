import { describe, expect, it } from "vitest";
import { type Bazhen, opening } from "./opening.ts";
import type { Stage } from "./setup-page.ts";
import type { Found, Started } from "./starting.ts";

const SOCKET = "/run/bazhen.sock";
const RUNS: Started = { kind: "runs", socket: SOCKET, warning: null };
const failed = (why: string): Started => ({ kind: "failed", why });

const NONE: Found = { bazhen: null, path: "/usr/bin", isSilent: false };
const FREE = { is: "ours", isOnPath: null } as const;

/** An app beside a computer as `here` says, whose starts come to `comes`, one after the other. */
function setup(here: Partial<Bazhen> = {}, ...comes: Started[]) {
  const did: string[] = [];
  const shown: Stage[] = [];
  const ran: string[] = [];
  const later: (() => void)[] = [];
  const opener = opening({
    installed: () => null,
    carries: () => false,
    damaged: () => Promise.resolve(null),
    find: () => {
      did.push("find");
      return Promise.resolve(NONE);
    },
    command: () => FREE,
    setUp: (isLinked) => {
      did.push(isLinked ? "set up with the command" : "set up");
      return Promise.resolve("/put/bazhen");
    },
    start: ({ bazhen, path }) => {
      did.push(path === null ? `start ${bazhen}` : `start ${bazhen} on ${path}`);
      return Promise.resolve(comes.shift() ?? RUNS);
    },
    ...here,
    show: (stage) => shown.push(stage),
    runs: (socket) => ran.push(socket),
    after: (_ms, run) => later.push(run),
  });
  /** Has the look take long enough to be shown. */
  const waits = () => {
    for (const run of later.splice(0)) run();
  };
  return { opener, did, shown, ran, waits, kinds: () => shown.map(({ kind }) => kind) };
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
    expect(shown[0]).toEqual({ kind: "nothing", command: FREE, isLinked: true, isSilent: false });
    expect([before, did.slice(1)]).toEqual([
      ["find"],
      ["set up with the command", "start /put/bazhen"],
    ]);
    expect([kinds().slice(1), ran]).toEqual([["setting-up", "starting"], [SOCKET]]);
  });

  it("leaves the command out where the box is empty", async () => {
    const { opener, did } = setup(CARRIES);
    opener.absent();
    await settled();
    opener.pressed("set-up");
    await settled();
    expect(did[1]).toBe("set up");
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

const BREW: Found = { bazhen: "/brew/bin/bazhen", path: "/brew/bin:/usr/bin", isSilent: false };
const brewed = () => Promise.resolve(BREW);
const silent = () => Promise.resolve({ bazhen: null, path: null, isSilent: true });
const unasked = () => setup({ ...CARRIES, find: () => Promise.reject(new Error("no more files")) });
/** A look that ends as the test says. */
function slowly() {
  const ends: ((found: Found) => void)[] = [];
  const find = () => new Promise<Found>((resolve) => void ends.push(resolve));
  return { find, end: (found: Found) => ends.shift()?.(found) };
}

describe("a Bazhen that somebody else put here", () => {
  it("is started by its own path with the terminals' PATH, and nothing is set up", async () => {
    const { opener, did, ran, kinds } = setup({ ...CARRIES, find: brewed });
    opener.absent();
    await settled();
    expect([did, ran, kinds()]).toEqual([
      ["start /brew/bin/bazhen on /brew/bin:/usr/bin"],
      [SOCKET],
      ["starting"],
    ]);
  });

  it("is named where it fails to start", async () => {
    const { opener, shown } = setup(
      { ...CARRIES, find: brewed },
      failed("first"),
      failed("second"),
    );
    opener.absent();
    await settled();
    expect(shown.at(-1)).toEqual({ kind: "failed", why: "second", found: "/brew/bin/bazhen" });
  });

  it("isn't looked for where the app has an install of its own, or brings no programs", async () => {
    const own = setup({ ...INSTALLED, ...CARRIES });
    const bare = setup();
    own.opener.absent();
    bare.opener.absent();
    await settled();
    expect([own.did, bare.did]).toEqual([["start /own/bazhen"], []]);
  });

  it("is said to be looked for once that takes a while, and once only", async () => {
    const { find, end } = slowly();
    const { opener, kinds, waits } = setup({ ...CARRIES, find });
    opener.absent();
    opener.absent();
    const before = kinds();
    waits();
    opener.absent();
    const during = kinds();
    end(NONE);
    await settled();
    waits();
    expect([before, during, kinds()]).toEqual([[], ["looking"], ["looking", "nothing"]]);
  });

  it("isn't started where another answered while it was looked for", async () => {
    const { find, end } = slowly();
    const { opener, did, shown, waits } = setup({ ...CARRIES, find });
    opener.absent();
    opener.answered();
    waits();
    end(BREW);
    await settled();
    expect([did, shown, opener.isHeld()]).toEqual([[], [], false]);
  });

  it("is looked for again as the person presses for a start, but never without a press", async () => {
    const { opener, did, kinds } = setup(CARRIES);
    opener.answered();
    opener.absent();
    await settled();
    const before = [...did];
    opener.pressed("start");
    opener.pressed("start");
    await settled();
    expect([before, did, kinds()]).toEqual([[], ["find"], ["gone", "nothing"]]);
  });

  it("may be there all the same where the login shell didn't say", async () => {
    const { opener, shown } = setup({ ...CARRIES, find: silent });
    opener.absent();
    await settled();
    expect(shown).toEqual([{ kind: "nothing", command: FREE, isLinked: true, isSilent: true }]);
  });

  it("may be there where the login shell couldn't be asked, unless another answered", async () => {
    const [first, second] = [unasked(), unasked()];
    first.opener.absent();
    second.opener.absent();
    second.opener.answered();
    await settled();
    expect([first.shown, second.shown]).toEqual([
      [{ kind: "nothing", command: FREE, isLinked: true, isSilent: true }],
      [],
    ]);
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
    expect(shown.at(-1)).toEqual({ kind: "failed", why: "second", found: null });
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

const findsBrews = () => Promise.resolve({ ...NONE, bazhen: "/brew/bazhen" });
/** What `damaged` says of an install, and how often it was asked. */
function hurt(isNewer: boolean) {
  const asked = { times: 0 };
  const damaged = () => {
    asked.times += 1;
    return Promise.resolve({ version: "0.3.0", isNewer });
  };
  return { damaged, asked };
}

describe("an install of the app's own that is damaged", () => {
  it("is said to be once its start failed twice, and set up again as the person presses", async () => {
    const { damaged } = hurt(false);
    const here = { ...INSTALLED, ...CARRIES, damaged };
    const { opener, did, shown, ran } = setup(here, failed("one"), failed("two"));
    opener.absent();
    await settled();
    expect(shown.at(-1)).toEqual({ kind: "damaged", why: "two" });
    expect(opener.isHeld()).toBe(false);
    opener.pressed("set-up");
    await settled();
    expect(did.slice(2)).toEqual(["set up", "start /put/bazhen"]);
    expect(ran).toEqual([SOCKET]);
  });

  it("is not looked for while it starts, nor in one that somebody else put here", async () => {
    const { damaged, asked } = hurt(false);
    const own = setup({ ...INSTALLED, ...CARRIES, damaged }, failed("one"), RUNS);
    own.opener.absent();
    const brews = setup({ ...CARRIES, find: findsBrews, damaged }, failed("one"), failed("two"));
    brews.opener.absent();
    await settled();
    expect([asked.times, own.ran, brews.kinds().at(-1)]).toEqual([0, [SOCKET], "failed"]);
  });

  it("is left alone by an app that brings no programs, or brings older ones", async () => {
    const bare = setup(
      { ...INSTALLED, damaged: hurt(false).damaged },
      failed("one"),
      failed("two"),
    );
    bare.opener.absent();
    const older = setup(
      { ...INSTALLED, ...CARRIES, damaged: hurt(true).damaged },
      failed("one"),
      failed("two"),
    );
    older.opener.absent();
    await settled();
    expect([bare.kinds().at(-1), older.kinds().at(-1)]).toEqual(["failed", "damaged-newer"]);
    older.opener.pressed("set-up");
    await settled();
    expect(older.did).toEqual(["start /own/bazhen", "start /own/bazhen"]);
  });

  it("isn't replaced by an older one where so much is missing that it can't be started", async () => {
    const older = setup({ ...CARRIES, damaged: hurt(true).damaged });
    older.opener.absent();
    const newer = setup({ ...CARRIES, damaged: hurt(false).damaged });
    newer.opener.absent();
    await settled();
    expect([older.shown, newer.kinds()]).toEqual([
      [{ kind: "damaged-newer", why: "", version: "0.3.0" }],
      ["nothing"],
    ]);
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
    await settled();
    opener.pressed("set-up");
    await settled();
    expect(shown.at(-1)).toEqual({
      kind: "not-set-up",
      why: "full",
      command: FREE,
      isLinked: false,
    });
    opener.pressed("set-up-linked");
    await settled();
    expect([tries, did]).toEqual([[false, true], ["find"]]);
  });
});

describe("a press", () => {
  it("counts once, and only for what the page shown offers", async () => {
    const { opener, did } = setup(CARRIES);
    opener.absent();
    await settled();
    for (const what of ["start", "open", "set-up", "set-up", "set-up-linked"]) opener.pressed(what);
    await settled();
    expect(did).toEqual(["find", "set up", "start /put/bazhen"]);
  });
});
