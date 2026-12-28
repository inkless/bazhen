import { describe, expect, it } from "vitest";
import { fakePage } from "./page.fixture.ts";
import {
  ANSWER_MS,
  LAST_ANSWER_MS,
  LATE_AFTER,
  LAST_OPENING_MS,
  QUIET_ANSWER_MS,
  QUIET_MS,
  SLEPT_MS,
  createReach,
} from "./reach.ts";

/** A reach over a fake page, with what it told its connection to do, and when. */
function reaching() {
  const fake = fakePage();
  const start = fake.env.now();
  const did: [string, number][] = [];
  const lates: number[] = [];
  const note = (what: string) => () => {
    did.push([what, fake.env.now() - start]);
    if (what !== "ask") begin();
  };
  const begin = () => {
    reach.opening();
    reach.began();
  };
  const reach = createReach(fake.env, {
    ask: note("ask"),
    late: () => void lates.push(fake.env.now() - start),
    again: note("again"),
    stuck: note("stuck"),
  });
  reach.start();
  const open = () => {
    reach.opening();
    reach.opened(true);
  };
  return { fake, reach, did, lates, open, begin };
}

const whats = (did: [string, number][]) => did.map(([what]) => what);

describe("a connection's reach as the page is shown again", () => {
  it("asks an open connection once, and opens another when nothing answers in time", () => {
    const { fake, did, open } = reaching();
    open();
    fake.show(false);
    fake.show(true);
    fake.goOnline();
    fake.advance(ANSWER_MS - 1);
    const waiting = [...did];
    fake.advance(1);
    expect([waiting, did]).toEqual([
      [["ask", 0]],
      [
        ["ask", 0],
        ["again", ANSWER_MS],
      ],
    ]);
  });

  it("keeps a connection on which anything is heard in time", () => {
    const { fake, reach, did, open } = reaching();
    open();
    fake.show(false);
    fake.sleep(3_600_000);
    fake.show(true);
    fake.advance(ANSWER_MS - 1);
    reach.heard(false);
    fake.advance(ANSWER_MS);
    expect(whats(did)).toEqual(["ask"]);
  });

  it("drops its question when the page is hidden again before the answer", () => {
    const { fake, did, open } = reaching();
    open();
    fake.show(false);
    fake.show(true);
    fake.show(false);
    fake.sleep(3_600_000);
    fake.advance(0);
    expect(whats(did)).toEqual(["ask"]);
  });

  it("begins again at once a connection that is still opening, and one that is down", () => {
    const { fake, reach, did } = reaching();
    fake.show(false);
    reach.opening();
    fake.show(true);
    const opening = whats(did);
    fake.show(false);
    reach.lost();
    fake.show(true);
    expect([opening, whats(did)]).toEqual([["again"], ["again", "again"]]);
  });

  it("says a connection that closes while asked is to be replaced at once, and no other", () => {
    const { fake, reach, open } = reaching();
    open();
    const unasked = reach.lost();
    open();
    fake.show(false);
    fake.show(true);
    expect([unasked, reach.lost()]).toEqual([false, true]);
  });
});

describe("a connection's reach as the network or the machine is back", () => {
  it("asks when the device comes online, unless nobody sees the page", () => {
    const { fake, did, open } = reaching();
    open();
    fake.show(false);
    fake.goOnline();
    const hidden = whats(did);
    fake.page.visible = true;
    fake.goOnline();
    expect([hidden, whats(did)]).toEqual([[], ["ask"]]);
  });

  it("tries at once a connection that is down when the device comes online, though hidden", () => {
    const { fake, reach, did, open } = reaching();
    open();
    fake.show(false);
    reach.lost();
    fake.goOnline();
    expect(whats(did)).toEqual(["again"]);
  });

  it("asks when a page left shown finds its machine slept, and not while it is awake", () => {
    const { fake, reach, did, open } = reaching();
    open();
    for (let second = 0; second < 60; second++) {
      fake.advance(1_000);
      reach.heard(false);
    }
    const awake = whats(did);
    fake.sleep(SLEPT_MS * 2);
    fake.advance(ANSWER_MS);
    expect([awake, whats(did).slice(-2)]).toEqual([[], ["ask", "again"]]);
  });

  it("asks nothing of a hidden page's connection however late its timers run", () => {
    const { fake, did, open } = reaching();
    open();
    fake.show(false);
    for (let minute = 0; minute < 10; minute++) {
      fake.sleep(60_000);
      fake.advance(0);
    }
    expect(did).toEqual([]);
  });
});

/** Has the daemon answer each question of `at` after `ms`, for `time`, once `first` was done. */
function answering(
  { fake, reach, did }: ReturnType<typeof reaching>,
  ms: number,
  time: number,
  first = () => undefined as void,
) {
  const end = fake.env.now() + time;
  const answers: number[] = [];
  let known = did.length;
  first();
  while (fake.env.now() < end) {
    fake.advance(100);
    for (const [what] of did.slice(known)) {
      if (what === "ask") {
        answers.push(fake.env.now() + ms);
      } else {
        // What the old socket was asked is never answered on the new one.
        answers.length = 0;
        reach.opened(true);
      }
    }
    known = did.length;
    while (answers[0] !== undefined && answers[0] <= fake.env.now()) {
      answers.shift();
      reach.heard(true);
    }
  }
}

describe("a connection's reach while the page is in sight", () => {
  it("asks once nothing was heard for a while, and opens another when no answer comes", () => {
    const { fake, did, open } = reaching();
    open();
    fake.advance(QUIET_MS + QUIET_ANSWER_MS);
    expect(did).toEqual([
      ["ask", QUIET_MS],
      ["again", QUIET_MS + QUIET_ANSWER_MS],
    ]);
  });

  it("says a connection is late a while before it is replaced, but not on a return", () => {
    const { fake, did, lates, open } = reaching();
    open();
    fake.show(false);
    fake.show(true);
    fake.advance(ANSWER_MS);
    open();
    fake.advance(QUIET_MS + QUIET_ANSWER_MS - 1);
    expect([whats(did), lates]).toEqual([
      ["ask", "again", "ask"],
      [ANSWER_MS + QUIET_MS + QUIET_ANSWER_MS * LATE_AFTER],
    ]);
  });

  it("asks nothing while the daemon talks, nor once the page is hidden", () => {
    const { fake, reach, did, open } = reaching();
    open();
    for (let times = 0; times < 20; times++) {
      fake.advance(QUIET_MS - 1);
      reach.heard(false);
    }
    fake.show(false);
    fake.advance(QUIET_MS * 20);
    expect(did).toEqual([]);
  });

  it("asks every few seconds and never replaces a connection that answers, however slow", () => {
    const all = [20, 2_500, 3_900].map((ms) => {
      const at = reaching();
      at.open();
      answering(at, ms, 600_000);
      return new Set(whats(at.did));
    });
    expect(all).toEqual(Array.from({ length: 3 }, () => new Set(["ask"])));
  });

  it("remembers a slow line for a while, so one quick answer doesn't make it a quick one", () => {
    const at = reaching();
    at.open();
    answering(at, 3_500, 60_000);
    answering(at, 100, 6_000);
    answering(at, 5_500, 60_000);
    expect(whats(at.did)).not.toContain("again");
  });

  it("gives the socket that replaces one the time the old one had to answer, as the line may be slow", () => {
    const { fake, reach, did, open } = reaching();
    open();
    fake.advance(QUIET_MS + QUIET_ANSWER_MS);
    const from = did.length;
    fake.advance(QUIET_ANSWER_MS - 1);
    const waiting = did.length - from;
    fake.advance(1);
    expect([waiting, whats(did).at(-1)]).toEqual([0, "stuck"]);
    reach.stop();
  });

  it("gives a line found to be slow its time as the page is shown again", () => {
    const at = reaching();
    at.open();
    answering(at, 2_500, 60_000);
    answering(at, 2_500, 60_000, () => {
      at.fake.show(false);
      at.fake.show(true);
    });
    expect(whats(at.did)).not.toContain("again");
  });

  it("waits longer after each question that got no answer, so a busy daemon keeps its connections", () => {
    const at = reaching();
    at.open();
    answering(at, 25_000, 600_000);
    const replaced = at.did.filter(([what]) => what === "again");
    expect([replaced.length, LAST_ANSWER_MS]).toEqual([2, 30_000]);
  });

  it("leaves alone a daemon that talks and doesn't know the question, but for a return", () => {
    const { fake, reach, did } = reaching();
    reach.opening();
    reach.opened(false);
    reach.heard(false);
    fake.advance(600_000);
    const inSight = whats(did);
    fake.show(false);
    fake.show(true);
    fake.advance(ANSWER_MS);
    reach.opened(false);
    reach.heard(false);
    fake.advance(600_000);
    expect([inSight, whats(did)]).toEqual([[], ["ask", "again"]]);
  });

  it("asks one that said other things first, once the daemon has answered on it", () => {
    const { fake, reach, did } = reaching();
    reach.opening();
    reach.opened(false);
    reach.heard(false);
    reach.heard(true);
    fake.advance(QUIET_MS);
    expect(whats(did)).toEqual(["ask"]);
  });

  it("has the others asked a second after one doesn't answer, and each but once", () => {
    const { fake, did, open } = reaching();
    const others = [0, 1].map(() => {
      const times: number[] = [];
      const other = createReach(fake.env, {
        ask: () => void times.push(fake.env.now()),
        late: () => undefined,
        again: () => undefined,
        stuck: () => undefined,
      });
      other.start();
      other.opening();
      other.opened(true);
      return { other, times };
    });
    open();
    fake.advance(QUIET_MS - 1);
    for (const { other } of others) other.heard(false);
    const from = fake.env.now();
    fake.advance(1 + ANSWER_MS + QUIET_ANSWER_MS - 1);
    expect(did.map(([what]) => what)).toEqual(["ask", "again"]);
    expect(others.map(({ times }) => times.map((at) => at - from))).toEqual([
      [1 + ANSWER_MS],
      [1 + ANSWER_MS],
    ]);
  });
});

/** How long each of the first `count` tries gets, each begun as the one before is given up. */
const limits = (fake: ReturnType<typeof fakePage>, did: [string, number][], count: number) => {
  const from = did.length;
  const start = fake.env.now();
  fake.advance(240_000);
  const at = did.slice(from, from + count).map(([, ms]) => ms + 1_000 - start);
  return at.map((ms, i) => ms - (at[i - 1] ?? 0));
};

/** Opens a connection at the third try, which takes 3.5 s, as where the network is only just back. */
function slowlyOpened() {
  const at = reaching();
  at.begin();
  at.fake.advance(ANSWER_MS * 3 + 3_500);
  at.reach.opened(true);
  at.did.length = 0;
  return at;
}

/** Shows the page after a minute away, its connection dead, and answers how long that takes to find. */
function deadReturn({ fake, did }: ReturnType<typeof reaching>) {
  fake.show(false);
  fake.sleep(60_000);
  const from = fake.env.now();
  fake.show(true);
  while (whats(did).at(-1) !== "again") fake.advance(10);
  return fake.env.now() - from;
}

/** How long a dead return takes after an answer that came over a sleep of `ms`, `noticed` before it. */
function returnAfterSleep(ms: number, noticed: boolean) {
  const at = reaching();
  at.open();
  at.fake.sleep(ms);
  if (noticed) at.fake.advance(0);
  at.reach.heard(true);
  return deadReturn(at);
}

describe("a connection's reach over how long things take", () => {
  it("finds it dead within a second on a return, though it opened slowly and was busy since", () => {
    const at = slowlyOpened();
    at.fake.advance(40);
    at.reach.heard(true);
    for (let second = 0; second < 300; second++) {
      at.fake.advance(1_000);
      at.reach.heard(false);
    }
    expect(deadReturn(at)).toBe(ANSWER_MS);
  });

  it("takes an answer for a fifth of what opening took, until the first one comes", () => {
    expect(deadReturn(slowlyOpened())).toBe(1_400);
  });

  it("keeps a slow line's live connection on a return right after it opened", () => {
    const { fake, reach, did } = slowlyOpened();
    fake.advance(2_500);
    reach.heard(true);
    fake.show(false);
    fake.show(true);
    fake.advance(2_500);
    reach.heard(true);
    expect(whats(did)).toEqual(["ask"]);
  });

  it("takes the answer to its first question for that, where it asked again meanwhile", () => {
    const at = slowlyOpened();
    at.fake.advance(QUIET_MS + 1_000);
    at.reach.heard(true);
    expect(deadReturn(at)).toBe((QUIET_MS + 1_000) * 2);
  });

  it("leaves out an answer that came once the machine had slept, before or after it was noticed", () => {
    const returns = [10_000, 25_000, 3_600_000].flatMap((slept) =>
      [false, true].map((noticed) => returnAfterSleep(slept, noticed)),
    );
    expect(new Set(returns)).toEqual(new Set([ANSWER_MS]));
  });

  it("says it is late on a return too, where it waits for longer than a second", () => {
    const { fake, reach, lates } = slowlyOpened();
    fake.advance(2_000);
    reach.heard(true);
    fake.show(false);
    fake.show(true);
    const from = lates.length;
    fake.advance(4_000 * LATE_AFTER - 1);
    const early = lates.length - from;
    fake.advance(1);
    expect([early, lates.length - from]).toEqual([0, 1]);
  });
});

describe("a connection's reach while it opens", () => {
  it("gives each try longer than the last up to a limit, and starts over once one opens", () => {
    const { fake, reach, did, begin } = reaching();
    begin();
    const first = limits(fake, did, 6);
    begin();
    reach.opened(true);
    reach.lost();
    begin();
    expect([first, limits(fake, did, 2)]).toEqual([
      [1_000, 2_000, 4_000, LAST_OPENING_MS, LAST_OPENING_MS, LAST_OPENING_MS],
      [1_000, 2_000],
    ]);
  });

  it("gives tries more time still where six in a row weren't enough, as the line may be that slow", () => {
    const { fake, did, begin } = reaching();
    begin();
    expect(limits(fake, did, 14).slice(5)).toEqual([
      8_000, 16_000, 16_000, 16_000, 16_000, 16_000, 16_000, 30_000, 30_000,
    ]);
  });

  it("gives a line known to be slow the several round trips that opening takes", () => {
    const at = reaching();
    at.open();
    answering(at, 2_500, 60_000);
    at.reach.lost();
    at.begin();
    at.did.length = 0;
    expect(limits(at.fake, at.did, 3)).toEqual([5_000, 10_000, 12_500]);
  });

  it("gives up none that hasn't begun, as it waits for its pass", () => {
    const { fake, reach, did } = reaching();
    reach.opening();
    fake.advance(120_000);
    expect(did).toEqual([]);
  });

  it("gives a try its time anew as another connection opens, which it had to wait for", () => {
    const { fake, did, begin } = reaching();
    begin();
    const other = createReach(fake.env, {
      ask: () => undefined,
      late: () => undefined,
      again: () => undefined,
      stuck: () => undefined,
    });
    fake.advance(ANSWER_MS - 1);
    other.opening();
    other.opened(true);
    fake.advance(ANSWER_MS - 1);
    const waiting = [...did];
    fake.advance(1);
    expect([waiting, did]).toEqual([[], [["stuck", ANSWER_MS * 2 - 1]]]);
  });

  it("tells that its connection is dead once a question got no answer in time, also on return", () => {
    const { fake, reach, open } = reaching();
    const told: string[] = [];
    fake.env.onNews((news) => told.push(news));
    open();
    fake.show(false);
    fake.show(true);
    fake.advance(ANSWER_MS - 1);
    const before = [...told];
    fake.advance(1);
    expect([before, told]).toEqual([["opened"], ["opened", "dead"]]);
    reach.stop();
  });

  it("leaves a hidden page's try alone", () => {
    const { fake, did, begin } = reaching();
    begin();
    fake.show(false);
    fake.advance(120_000);
    expect(did).toEqual([]);
  });

  it("does nothing more once stopped, and leaves no timer", () => {
    const { fake, reach, did, open } = reaching();
    open();
    fake.show(true);
    reach.stop();
    fake.show(true);
    fake.goOnline();
    fake.advance(120_000);
    expect([whats(did), fake.timers()]).toEqual([["ask"], 0]);
  });
});
