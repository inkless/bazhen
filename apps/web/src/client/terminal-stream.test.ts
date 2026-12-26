import { STREAM_FRAME_MAX_BYTES, type StreamServerFrame } from "@bazhen/protocol/web";
import { describe, expect, it } from "vitest";
import { LAST_RETRY_MS, POLICY_CLOSE } from "./client.ts";
import { PAGE, fakePage } from "./page.fixture.ts";
import {
  FIRST_REATTACH_MS,
  LAST_REATTACH_MS,
  PING_EVERY_MS,
  SAY_WHY_AFTER_MS,
  type StreamStatus,
  openTerminalStream,
} from "./terminal-stream.ts";

const ATTACHMENT = "att_0123456789ab7000800000000000000a";
const SIZE = { cols: 80, rows: 24 };
const DRIVING = { kind: "attached", driving: true, driven: null, late: false };
const WATCHING = { kind: "attached", driving: false, driven: null, late: false };
const HELLO = { type: "hello", protocolId: PAGE, mode: "interactive", ...SIZE };
const ENGAGE = { type: "engage" };
const PING = { type: "ping" };
const HIDDEN = { type: "shown", shown: false };
const SHOWN = { type: "shown", shown: true };

const bytes = (text: string) => new TextEncoder().encode(text);

const lease = (driver: boolean, epoch: number, device?: string): StreamServerFrame => ({
  type: "lease",
  driver,
  epoch,
  driven: device !== undefined,
  driverDevice: device,
});

/**
 * A view of a terminal over a fake page, with what it was told and what its daemon can do. It
 * closes its stream as it is told the first status `closesOn` picks.
 */
function view(closesOn: (status: StreamStatus) => boolean = () => false) {
  const fake = fakePage();
  let cutOffs = 0;
  const statuses: StreamStatus[] = [];
  const drawn: unknown[] = [];
  const stream = openTerminalStream({ ...fake.env, cutOff: () => cutOffs++ }, "term_1", SIZE, {
    status: (status) => {
      statuses.push(status);
      if (closesOn(status)) stream.close();
    },
    snapshot: (historyLines) => drawn.push({ historyLines }),
    output: (output) => drawn.push(new TextDecoder().decode(output)),
    geometry: (size) => drawn.push(size),
    hiding: () => void stream.report(bytes("blur")),
    notice: (message) => drawn.push({ message }),
  });
  const say = (...frames: StreamServerFrame[]) => {
    for (const frame of frames) fake.last().events.message(JSON.stringify(frame));
  };
  /** The daemon answers the view's hello with a snapshot, and `leased` before `attached`. */
  const attach = (leased: StreamServerFrame = lease(false, 1)) => {
    fake.last().events.open();
    say({ type: "snapshot_start", historyLines: 500 }, { type: "geometry", ...SIZE }, leased);
    fake.last().events.message(bytes("screen"));
    say(
      { type: "snapshot_end" },
      { type: "attached", attachmentId: ATTACHMENT, resumeToken: "again" },
    );
  };
  return {
    fake,
    stream,
    drawn,
    statuses,
    say,
    cutOffs: () => cutOffs,
    status: () => statuses.at(-1),
    attach,
    /** What the view sent on its latest socket after its hello. */
    sent: () => fake.last().sent.slice(1),
  };
}

const isLost = (status: StreamStatus) => status.kind === "reconnecting";
const isLate = (status: StreamStatus) => status.kind === "attached" && status.late;

/** Picks the first status that says a late socket is on time again. */
function onTimeAgain() {
  let was = false;
  return (status: StreamStatus) => {
    const back = was && !isLate(status);
    was = isLate(status);
    return back;
  };
}

/** Loses the latest socket, or has `fail` fail it, and answers how long the next one takes to open. */
function waitAfterLoss(
  fake: ReturnType<typeof fakePage>,
  fail = () => fake.last().events.close(1006),
): number {
  const count = fake.sockets.length;
  fail();
  let waited = 0;
  while (fake.sockets.length === count && waited < 60_000) {
    fake.advance(FIRST_REATTACH_MS);
    waited += FIRST_REATTACH_MS;
  }
  return waited;
}

describe("a terminal's stream as it attaches", () => {
  it("says hello on the terminal's own path, and hands on its screen in the order it came", () => {
    const { fake, attach, drawn, statuses } = view();
    attach();
    expect({ path: fake.last().path, sent: fake.last().sent, drawn, statuses }).toEqual({
      path: "/v1/terminals/term_1/stream",
      sent: [HELLO],
      drawn: [{ historyLines: 500 }, SIZE, "screen"],
      statuses: [{ kind: "connecting" }, WATCHING],
    });
  });

  it("sends a size that changed while it attached, once, and none while it hasn't", () => {
    const { fake, stream, say, sent } = view();
    fake.last().events.open();
    stream.resize({ cols: 100, rows: 30 });
    const before = sent();
    say({ type: "attached", attachmentId: ATTACHMENT });
    stream.resize({ cols: 100, rows: 30 });
    expect([before, sent()]).toEqual([[], [{ type: "resize", cols: 100, rows: 30 }]]);
  });
});

describe("a terminal's lease", () => {
  it("is asked for just before the first key, which goes out without waiting for it", () => {
    const { stream, attach, sent } = view();
    attach(lease(false, 1, "Phone"));
    const taken = [stream.type(bytes("a")), stream.type(bytes("b"))];
    expect([taken, sent()]).toEqual([
      [true, true],
      [ENGAGE, "a", "b"],
    ]);
  });

  it("isn't asked for twice when another view's lease crosses the ask", () => {
    const { stream, attach, say, sent } = view();
    attach();
    stream.type(bytes("a"));
    say(lease(false, 2, "Phone"));
    stream.type(bytes("b"));
    expect(sent()).toEqual([ENGAGE, "a", "b"]);
  });

  it("is asked for again by the first key after another view took it", () => {
    const { stream, attach, say, sent, statuses } = view();
    attach();
    stream.type(bytes("a"));
    say(lease(true, 2), lease(false, 3, "Phone"));
    stream.type(bytes("b"));
    expect([sent(), statuses.slice(-2)]).toEqual([
      [ENGAGE, "a", ENGAGE, "b"],
      [DRIVING, { ...WATCHING, driven: { device: "Phone" } }],
    ]);
  });

  it("is never asked for by a report, which goes out only while this view drives", () => {
    const { stream, attach, say, sent } = view();
    attach();
    const watching = stream.report(bytes("wheel"));
    stream.type(bytes("a"));
    say(lease(true, 2));
    expect([watching, stream.report(bytes("focus")), sent()]).toEqual([
      false,
      true,
      [ENGAGE, "a", "focus"],
    ]);
  });
});

describe("a terminal's view that nobody can see", () => {
  it("says so once as it leaves the page, and once as it is back", () => {
    const { stream, attach, sent } = view();
    attach();
    for (const onPage of [true, false, false, true, true]) stream.show(onPage);
    expect(sent()).toEqual([HIDDEN, SHOWN]);
  });

  it("says so when its page goes to the background, and when it comes back", () => {
    const { fake, attach, sent } = view();
    attach();
    fake.show(false);
    const hidden = sent();
    fake.show(true);
    expect([hidden, sent()]).toEqual([[HIDDEN], [HIDDEN, SHOWN]]);
  });

  it("stays hidden until both it and its page are back", () => {
    const { fake, stream, attach, sent } = view();
    attach();
    stream.show(false);
    fake.show(false);
    fake.show(true);
    const offPage = sent();
    stream.show(true);
    expect([offPage, sent()]).toEqual([[HIDDEN], [HIDDEN, SHOWN]]);
  });

  it("says so again once it has reattached, and not before", () => {
    const { fake, attach, sent } = view();
    attach();
    fake.show(false);
    fake.last().events.close(1006);
    fake.advance(FIRST_REATTACH_MS);
    fake.last().events.open();
    const attaching = sent();
    fake.last().sent.length = 0;
    attach();
    expect([attaching, sent()]).toEqual([[], [HIDDEN]]);
  });

  it("drives no more at once, and asks for the lease before the first key after it is shown", () => {
    const { fake, stream, attach, say, sent, status } = view();
    attach();
    stream.type(bytes("a"));
    say(lease(true, 2));
    fake.show(false);
    const hidden = status();
    fake.show(true);
    stream.type(bytes("b"));
    expect([hidden, sent()]).toEqual([WATCHING, [ENGAGE, "a", "blur", HIDDEN, SHOWN, ENGAGE, "b"]]);
  });

  it("sends what it reports as it is hidden first, while it still drives", () => {
    const { fake, stream, attach, say, sent } = view();
    attach();
    stream.type(bytes("a"));
    say(lease(true, 2));
    fake.show(false);
    expect(sent().slice(2)).toEqual(["blur", HIDDEN]);
  });

  // The daemon grants the ask before it reads what follows it, so the report comes from the driver.
  it("sends what it reports as it is hidden while its ask for the lease is on its way", () => {
    const { fake, stream, attach, sent } = view();
    attach();
    stream.type(bytes("a"));
    fake.show(false);
    expect(sent()).toEqual([ENGAGE, "a", "blur", HIDDEN]);
  });

  it("isn't taken to drive by the grant of an ask it made before it was hidden", () => {
    const { fake, stream, attach, say, sent, status } = view();
    attach();
    stream.type(bytes("a"));
    fake.show(false);
    fake.show(true);
    say(lease(true, 2));
    const granted = status();
    stream.type(bytes("b"));
    say(lease(false, 2), lease(true, 3));
    expect([granted, sent(), status()]).toEqual([
      WATCHING,
      [ENGAGE, "a", "blur", HIDDEN, SHOWN, ENGAGE, "b"],
      DRIVING,
    ]);
  });
});

describe("a terminal's view held as shown", () => {
  it("keeps the lease while nobody can see it, and says so once every hold is released", () => {
    const { fake, stream, attach, say, sent } = view();
    attach();
    stream.type(bytes("a"));
    say(lease(true, 2));
    const [one, two] = [stream.holdShown(), stream.holdShown()];
    stream.show(false);
    fake.show(false);
    one();
    const held = [stream.report(bytes("b")), sent()];
    two();
    expect([held, sent()]).toEqual([
      [true, [ENGAGE, "a", "b"]],
      [ENGAGE, "a", "b", "blur", HIDDEN],
    ]);
  });

  it("says nothing as it is released where it can be seen", () => {
    const { stream, attach, sent } = view();
    attach();
    const release = stream.holdShown();
    stream.show(false);
    stream.show(true);
    release();
    expect(sent()).toEqual([]);
  });
});

it("names its attachment only while it is attached", () => {
  const { fake, stream, attach } = view();
  const before = stream.attachment();
  attach();
  const attached = stream.attachment();
  fake.last().events.close(1006);
  expect([before, typeof attached, stream.attachment()]).toEqual([null, "string", null]);
});

describe("a terminal's lease asked for ahead of a key", () => {
  it("is asked for once, with what is reported next before the key", () => {
    const { stream, attach, sent } = view();
    attach();
    const asked = [stream.take(), stream.take()];
    stream.report(bytes("focus"));
    stream.type(bytes("a"));
    expect([asked, sent()]).toEqual([
      [true, false],
      [ENGAGE, "focus", "a"],
    ]);
  });
});

describe("a terminal's input", () => {
  it("asks for the lease again if the socket was lost before the first ask was answered", () => {
    const { fake, stream, attach, sent } = view();
    attach();
    stream.type(bytes("a"));
    fake.last().events.close(1006);
    fake.advance(FIRST_REATTACH_MS);
    attach();
    stream.type(bytes("b"));
    expect(sent()).toEqual([ENGAGE, "b"]);
  });

  it("is dropped, not queued, while the socket is down", () => {
    const { fake, stream, attach, sent } = view();
    attach();
    fake.last().events.close(1006);
    const typed = stream.type(bytes("lost"));
    fake.advance(FIRST_REATTACH_MS);
    attach();
    expect([typed, sent()]).toEqual([false, []]);
  });

  it("goes out in frames no larger than the daemon takes", () => {
    const { stream, attach, sent } = view();
    attach();
    stream.type(bytes("x".repeat(STREAM_FRAME_MAX_BYTES + 1)));
    expect(
      sent()
        .slice(1)
        .map((frame) => String(frame).length),
    ).toEqual([STREAM_FRAME_MAX_BYTES, 1]);
  });
});

describe("a terminal's stream that is lost", () => {
  it("reattaches naming the attachment it had, and doesn't take the lease back by itself", () => {
    const { fake, stream, attach, say, statuses } = view();
    attach();
    stream.type(bytes("a"));
    say(lease(true, 2));
    fake.last().events.close(1006);
    fake.advance(FIRST_REATTACH_MS);
    attach();
    expect([fake.last().sent, statuses.slice(-2)]).toEqual([
      [{ ...HELLO, resumes: { attachmentId: ATTACHMENT, token: "again" } }],
      [{ kind: "reconnecting", why: null }, WATCHING],
    ]);
  });

  it("waits longer after each failure up to a limit, and starts over once it has its screen", () => {
    const { fake, attach } = view();
    const wait = () => waitAfterLoss(fake);
    const waits = Array.from({ length: 6 }, wait);
    attach();
    expect([waits, wait()]).toEqual([
      [250, 500, 1000, 2000, 4000, LAST_REATTACH_MS],
      FIRST_REATTACH_MS,
    ]);
  });

  it("tries at once when the device is back online or the page is shown", () => {
    const { fake } = view();
    const counts = [() => fake.goOnline(), () => fake.show(true)].map((wake) => {
      fake.last().events.close(1006);
      const before = fake.sockets.length;
      wake();
      return fake.sockets.length - before;
    });
    expect(counts).toEqual([1, 1]);
  });

  it("is late after one unanswered ping, and on time once anything arrives", () => {
    const { fake, attach, statuses, sent } = view();
    attach();
    fake.advance(2 * PING_EVERY_MS);
    fake.last().events.message(bytes("alive"));
    expect([sent(), statuses.slice(-2)]).toEqual([
      [PING, PING],
      [{ ...WATCHING, late: true }, WATCHING],
    ]);
  });

  it("gives up a socket that misses two pongs without waiting for its close", () => {
    const { fake, attach, status, drawn } = view();
    attach();
    const before = drawn.length;
    fake.advance(3 * PING_EVERY_MS);
    const given = [fake.at(0).closed, status()];
    fake.at(0).events.message(bytes("stale"));
    fake.advance(FIRST_REATTACH_MS);
    expect([given, status(), fake.sockets.length, drawn.slice(before)]).toEqual([
      [true, { kind: "reconnecting", why: null }],
      { kind: "reconnecting", why: null },
      2,
      [],
    ]);
  });
});

describe("a terminal's stream the daemon can't open just now", () => {
  const WHY = "its holder can't be reached";
  const LATE: StreamServerFrame = { type: "error", code: "unavailable", message: WHY };

  it("closes its socket and tries again, and shows its screen once the daemon can", () => {
    const { fake, say, attach, statuses } = view();
    fake.last().events.open();
    say(LATE);
    fake.advance(FIRST_REATTACH_MS);
    attach();
    expect([fake.at(0).closed, fake.sockets.length, statuses]).toEqual([
      true,
      2,
      [{ kind: "connecting" }, { kind: "reconnecting", why: null }, WATCHING],
    ]);
  });

  it("is asked for less often after each refusal, up to a limit", () => {
    const { fake, say } = view();
    const waits = Array.from({ length: 6 }, () => waitAfterLoss(fake, () => say(LATE)));
    expect(waits).toEqual([250, 500, 1000, 2000, 4000, LAST_REATTACH_MS]);
  });

  it("isn't asked for again once the view closes while it waits to", () => {
    const { fake, stream, say, status } = view();
    say(LATE);
    const waiting = status();
    stream.close();
    fake.advance(LAST_REATTACH_MS);
    expect([waiting, fake.sockets.length, fake.timers()]).toEqual([
      { kind: "reconnecting", why: null },
      1,
      0,
    ]);
  });

  it("says why only once it has failed for a while, and starts over once it has its screen", () => {
    const { fake, say, attach, status } = view();
    const early = new Set<string>();
    for (let waited = 0; waited < SAY_WHY_AFTER_MS;) {
      waited += waitAfterLoss(fake, () => say(LATE));
      early.add(JSON.stringify(status()));
    }
    say(LATE);
    const long = status();
    fake.advance(LAST_REATTACH_MS);
    attach();
    say(LATE);
    expect([early, long, status()]).toEqual([
      new Set([JSON.stringify({ kind: "reconnecting", why: null })]),
      { kind: "reconnecting", why: WHY },
      { kind: "reconnecting", why: null },
    ]);
  });
});

describe("a terminal's stream the daemon cut off", () => {
  it("has the client check the pairing once, and tries on as rarely as the client does", () => {
    const { fake, attach, cutOffs } = view();
    attach();
    fake.last().events.close(POLICY_CLOSE);
    const waits = Array.from({ length: 9 }, () => waitAfterLoss(fake));
    expect([cutOffs(), waits.slice(-2)]).toEqual([1, [LAST_RETRY_MS, LAST_RETRY_MS]]);
  });
});

describe("a terminal's stream that ends", () => {
  it.each<[string, (status: StreamStatus) => boolean]>([
    ["lost", isLost],
    ["late", isLate],
  ])("stays closed when the view closes it as it is told the socket is %s", (_what, closesOn) => {
    const { fake, attach } = view(closesOn);
    attach();
    fake.advance(2 * PING_EVERY_MS);
    fake.at(0).events.close(1006);
    fake.advance(LAST_REATTACH_MS);
    expect([fake.sockets.length, fake.timers()]).toEqual([1, 0]);
  });

  it("hands on nothing more when the view closes it as it is told the socket is on time again", () => {
    const { fake, attach, drawn } = view(onTimeAgain());
    attach();
    const before = drawn.length;
    fake.advance(2 * PING_EVERY_MS);
    fake.last().events.message(bytes("after"));
    expect(drawn.slice(before)).toEqual([]);
  });

  it.each<[string, string, StreamStatus]>([
    ["its terminal closed", '{"type":"closed"}', { kind: "ended", why: "closed" }],
    [
      "the daemon refused it",
      '{"type":"error","code":"refused","message":"no"}',
      { kind: "ended", why: "refused", message: "no" },
    ],
    ["a frame can't be read", '{"type":"sideways"}', { kind: "ended", why: "unreadable" }],
  ])("says so and doesn't come back when %s", (_why, frame, ended) => {
    const { fake, attach, status } = view();
    attach();
    fake.last().events.message(frame);
    fake.last().events.close(1000);
    fake.goOnline();
    expect([status(), fake.last().closed, fake.sockets.length, fake.timers()]).toEqual([
      ended,
      true,
      1,
      0,
    ]);
  });

  it("closes its socket and leaves no timer when the view closes it, telling nothing more", () => {
    const { fake, stream, attach, statuses } = view();
    attach();
    const told = statuses.length;
    stream.close();
    fake.last().events.close(1000);
    fake.goOnline();
    expect([fake.last().closed, fake.timers(), fake.sockets.length, statuses.length]).toEqual([
      true,
      0,
      1,
      told,
    ]);
  });
});
