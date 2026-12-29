import { describe, expect, it } from "vitest";
import {
  ANSWER_MS,
  ASLEEP_PAUSE_MS,
  ENDING_MS,
  FIRST_PAUSE_MS,
  LONGEST_PAUSE_MS,
  PROBE_MS,
  STOOD_MS,
  type State,
  greetingOf,
  lineTo,
  whyEnded,
} from "./line.ts";
import type { Ended, Forward, Hears } from "./ssh.ts";

const ID = "host_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";
const MAC = { destination: "mac", daemonId: ID, port: 7900, appId: "a".repeat(32), name: "Mac" };
const PASS = "pass-0123456789abcdef";
const LOST: Ended = { code: 255, complaint: "Connection closed.\n", isMissing: false };

/** A call as the line made it, and the other side's part in it. */
interface Made {
  readonly to: string;
  readonly forward: Forward | null;
  readonly heard: string[];
  isHungUp: boolean;
  /** It doesn't end as it is hung up. */
  isStuck: boolean;
  says(said: object): void;
  prints(text: string): void;
  ends(how?: Partial<Ended>): void;
}

/** Past all that waits for no time to go by. */
const settled = async () => {
  for (let turn = 0; turn < 10; turn += 1) await Promise.resolve();
};

/** A world where time and the other side are the test's. */
function fakeWorld() {
  let time = 0;
  const waits = new Set<{ at: number; run: () => void }>();
  const calls: Made[] = [];
  /** Which sockets answer; one that isn't named answers at once. */
  const silent = new Map<string, Promise<boolean>>();
  return {
    calls,
    silent,
    last: (): Made => {
      const made = calls.at(-1);
      if (made === undefined) throw new Error("no call was made");
      return made;
    },
    pass: async (ms: number) => {
      const until = time + ms;
      for (;;) {
        const [due] = [...waits].filter(({ at }) => at <= until).toSorted((a, b) => a.at - b.at);
        if (due === undefined) break;
        time = due.at;
        waits.delete(due);
        due.run();
        await settled();
      }
      time = until;
    },
    world: {
      call(to: string, forward: Forward | null, hears: Hears) {
        const made: Made = {
          to,
          forward,
          heard: [],
          isHungUp: false,
          isStuck: false,
          says: (said) => made.prints(`bazhen-remote ${JSON.stringify({ v: 1, ...said })}\n`),
          prints: (text) => hears.said(new TextEncoder().encode(text)),
          ends: (how = {}) => hears.ended({ ...LOST, ...how }),
        };
        calls.push(made);
        return {
          say: (line: string) => made.heard.push(line),
          hangUp() {
            if (made.isHungUp) return;
            made.isHungUp = true;
            void Promise.resolve().then(() => {
              if (!made.isStuck) made.ends({ code: 0, complaint: "" });
            });
          },
        };
      },
      socket: () => `/run/${calls.length + 1}`,
      answers: (path: string) => silent.get(path) ?? Promise.resolve(true),
      after(ms: number, run: () => void) {
        const wait = { at: time + ms, run };
        waits.add(wait);
        return () => waits.delete(wait);
      },
      now: () => time,
    },
  };
}

const greets = (fields: object = {}) => ({ greeting: { daemonId: ID, port: 7900, ...fields } });
const gives = (pass = PASS) => ({ pass: { pass, expiresInMs: 600_000 } });

function started(own?: number) {
  const fake = fakeWorld();
  const states: State[] = [];
  const leads: (string | null)[] = [];
  const line = lineTo(
    MAC,
    () => "PC",
    fake.world,
    {
      stands: (state) => states.push(state),
      leads: (path) => leads.push(path),
      greeted: () => undefined,
    },
    own,
  );
  const comesUp = async (made = fake.last()) => {
    made.says(greets());
    made.says(gives());
    await settled();
  };
  line.call();
  return { ...fake, line, states, leads, comesUp, state: () => states.at(-1) };
}

describe("the line to another computer", () => {
  it("calls with a forward to its page, says who the app is once greeted, and is up with a pass", async () => {
    const { calls, line, last, state, leads } = started();
    const before = [last().heard.length, line.pass(), state()];
    last().says(greets());
    const asked = last().heard.map((said) => JSON.parse(said));
    last().says(gives());
    await settled();
    expect(before).toEqual([0, null, { kind: "connecting" }]);
    expect(asked).toEqual([{ v: 1, id: MAC.appId, name: "PC" }]);
    expect([line.pass(), state(), leads]).toEqual([PASS, { kind: "up" }, ["/run/1"]]);
    expect(calls).toMatchObject([{ to: "mac", forward: { socket: "/run/1", port: 7900 } }]);
  });

  it("asks a Bazhen one version apart in the lower version, and none further apart", () => {
    const became = [3, 4, 5, 6, 7].map((v) => {
      const { last, state } = started(5);
      last().says({ v, ...greets() });
      return last()
        .heard.map((said) => JSON.parse(said).v)
        .concat(state()?.kind);
    });
    expect(became).toEqual([
      ["stopped"],
      [4, "connecting"],
      [5, "connecting"],
      [5, "connecting"],
      ["stopped"],
    ]);
  });

  it("takes each newer pass, and asks for one as its page is refused, once a second", async () => {
    const { line, last, comesUp, pass } = started();
    await comesUp();
    last().says(gives("newer-0123456789abcdef"));
    expect(line.pass()).toBe("newer-0123456789abcdef");
    await pass(1_000);
    line.refused();
    line.refused();
    expect(last().heard).toHaveLength(2);
  });

  it("calls again with the port its page has now", async () => {
    const { calls, leads } = started();
    calls[0]?.says(greets({ port: 7955 }));
    await settled();
    expect([calls[0]?.isHungUp, calls[0]?.heard]).toEqual([true, []]);
    expect(calls[1]?.forward).toEqual({ socket: "/run/2", port: 7955 });
    calls[1]?.says(greets({ port: 7955 }));
    calls[1]?.says(gives());
    await settled();
    expect(leads).toEqual(["/run/2"]);
  });

  it("calls at once for the first other port, and with pauses for those after it", async () => {
    const { calls, last, state, pass } = started();
    last().says(greets({ port: 7955 }));
    await settled();
    last().says(greets({ port: 7956 }));
    await settled();
    expect([calls.length, state()]).toEqual([
      2,
      { kind: "away", why: "Bazhen on Mac is at another port each time." },
    ]);
    for (let time = 0; time < 60; time += 1) {
      await pass(1_000);
      last().says(greets({ port: 8_000 + time }));
    }
    expect(calls.length).toBeLessThan(8);
  });

  it("makes no call while one that was hung up still runs, and says so", async () => {
    const { calls, line, last, state, pass } = started();
    line.show(true);
    last().isStuck = true;
    await pass(ANSWER_MS + FIRST_PAUSE_MS);
    expect([calls.length, last().isHungUp, state()]).toEqual([1, true, { kind: "connecting" }]);
    await pass(ENDING_MS);
    const why = "The last ssh to Mac hasn't ended. Once it has, Mac is called again.";
    expect(state()).toEqual({ kind: "away", why });
    await pass(60 * 60_000);
    expect(calls).toHaveLength(1);
    last().ends();
    expect([calls.length, state()]).toEqual([2, { kind: "connecting" }]);
  });

  it("makes one call beside one that doesn't end where the person asks for it, and never a third", async () => {
    const { calls, line, last, pass } = started();
    line.show(true);
    last().isStuck = true;
    await pass(ANSWER_MS + FIRST_PAUSE_MS + ENDING_MS);
    line.call();
    line.call();
    expect(calls).toHaveLength(2);
    last().isStuck = true;
    await pass(ANSWER_MS + FIRST_PAUSE_MS);
    line.call();
    await pass(60 * 60_000);
    expect([calls.length, last().isHungUp]).toEqual([2, true]);
    calls[0]?.ends();
    expect(calls).toHaveLength(2);
    calls[1]?.ends();
    expect(calls).toHaveLength(3);
  });

  it("stays as it is when one that was stuck ends at last", async () => {
    const { calls, line, last, states, comesUp, pass } = started();
    line.show(true);
    last().isStuck = true;
    await pass(ANSWER_MS + FIRST_PAUSE_MS + ENDING_MS);
    line.call();
    await comesUp();
    const before = states.length;
    calls[0]?.ends();
    await pass(60 * 60_000);
    expect([calls.length, states.length - before, line.pass()]).toEqual([2, 0, PASS]);
  });

  it("tries once whether Bazhen is reached, however many passes come before that", async () => {
    const { last, line, state, world } = started();
    let tries = 0;
    const answer = Promise.withResolvers<boolean>();
    world.answers = () => {
      tries += 1;
      return answer.promise;
    };
    last().says(greets());
    for (let time = 0; time < 50; time += 1)
      last().says(gives(`pass-${String(time).padStart(16, "0")}`));
    answer.resolve(true);
    await settled();
    expect([tries, state(), line.pass()]).toEqual([1, { kind: "up" }, "pass-0000000000000049"]);
  });

  it("waits for the person where ssh isn't let in", async () => {
    const { calls, last, state, line, pass } = started();
    line.show(true);
    last().ends({
      complaint: "me@mac: Permission denied (publickey).\r\nConnection closed by UNKNOWN\r\n",
    });
    await pass(60 * 60_000);
    expect([calls.length, state()]).toEqual([
      1,
      { kind: "stopped", why: "me@mac: Permission denied (publickey).", isRemoved: false },
    ]);
  });

  it("calls one that comes and goes with longer pauses, until it has stood for a while", async () => {
    const { calls, last, line, comesUp, pass } = started();
    line.show(true);
    for (let time = 0; time < 60; time += 1) {
      await comesUp();
      last().ends();
      await pass(1_000);
    }
    expect(calls.length).toBeLessThan(8);
    await pass(LONGEST_PAUSE_MS);
    await comesUp();
    await pass(STOOD_MS);
    const made = calls.length;
    last().ends();
    await pass(FIRST_PAUSE_MS);
    expect(calls).toHaveLength(made + 1);
  });

  it("gives another Bazhen at that address no id and no pass's use", async () => {
    const { calls, last, state, line } = started();
    last().says(greets({ daemonId: ID.replace("host_0", "host_1") }));
    last().says(gives());
    expect(state()).toMatchObject({ kind: "stopped", isRemoved: false });
    expect([calls.length, last().heard, last().isHungUp, line.pass()]).toEqual([1, [], true, null]);
  });

  it("calls a computer that is shown again and again, each pause twice the last", async () => {
    const { calls, line, last, state, leads, pass } = started();
    line.show(true);
    const pauses = [];
    for (let time = 1; time <= 7; time += 1) {
      last().ends();
      const made = calls.length;
      let waited = 0;
      while (calls.length === made) {
        await pass(500);
        waited += 500;
      }
      pauses.push(waited);
    }
    expect(pauses).toEqual([
      1_000,
      2_000,
      4_000,
      8_000,
      16_000,
      LONGEST_PAUSE_MS,
      LONGEST_PAUSE_MS,
    ]);
    last().ends();
    expect(state()).toEqual({ kind: "away", why: "Connection closed." });
    expect(leads.at(-1)).toBeNull();
  });

  it("leaves one nobody looks at asleep, and calls it as the person looks", async () => {
    const { calls, line, last, comesUp, pass } = started();
    await comesUp();
    last().ends();
    await pass(ASLEEP_PAUSE_MS - 1);
    expect(calls).toHaveLength(1);
    await pass(1);
    expect(calls).toHaveLength(2);
    last().ends();
    line.show(true);
    expect(calls).toHaveLength(3);
  });

  it("calls again soon where the other side ended the call itself", async () => {
    const { calls, last, comesUp, pass, line } = started();
    await comesUp();
    last().ends({ code: 1 });
    expect(line.pass()).toBeNull();
    await pass(FIRST_PAUSE_MS);
    expect(calls).toHaveLength(2);
  });

  it("gives up a call that says nothing", async () => {
    const { last, state, pass } = started();
    last().prints("Welcome\n");
    await pass(ANSWER_MS);
    expect([last().isHungUp, state()]).toEqual([
      true,
      { kind: "away", why: "It took too long to answer." },
    ]);
  });

  it("isn't up where ssh lets nothing through to Bazhen", async () => {
    const { silent, comesUp, state, leads } = started();
    silent.set("/run/1", Promise.resolve(false));
    await comesUp();
    expect(state()).toMatchObject({ kind: "away" });
    expect(leads).toEqual([null]);
  });

  it.each([
    ["revoked", true],
    ["held_key", false],
    ["one of a later version", false],
  ])("waits for the person once refused as %s", async (code, isRemoved) => {
    const { calls, line, last, state, comesUp, pass } = started();
    await comesUp();
    last().says({ refused: { code, message: "No." } });
    await pass(ASLEEP_PAUSE_MS);
    line.show(true);
    line.check();
    expect([calls.length, line.pass(), last().isHungUp]).toEqual([1, null, true]);
    expect(state()).toEqual({ kind: "stopped", why: "No.", isRemoved });
    line.call();
    expect(calls).toHaveLength(2);
  });

  it("calls again by itself where Bazhen isn't running there yet", async () => {
    const { calls, last, state, pass } = started();
    last().says({ refused: { code: "not_running", message: "Not running." } });
    last().ends({ code: 3 });
    expect(state()).toEqual({ kind: "away", why: "Not running." });
    await pass(FIRST_PAUSE_MS);
    expect(calls).toHaveLength(2);
  });

  it("goes no further with what it can't read", async () => {
    const { line, last, state, comesUp } = started();
    await comesUp();
    last().prints("bazhen-remote {oops\n");
    expect([line.pass(), state()]).toEqual([
      null,
      { kind: "stopped", why: "What Bazhen on Mac said can't be read.", isRemoved: false },
    ]);
  });

  it("is left as it is after a sleep it outlived, but for a new pass", async () => {
    const { calls, line, last, comesUp, pass, leads } = started();
    await comesUp();
    line.check();
    await settled();
    await pass(PROBE_MS);
    expect([calls.length, last().heard.length, leads]).toEqual([1, 2, ["/run/1"]]);
  });

  it("makes a call beside one that no longer answers, which then takes its place", async () => {
    const { calls, line, silent, comesUp, pass, leads, states } = started();
    await comesUp();
    silent.set("/run/1", new Promise(() => undefined));
    line.check();
    await pass(PROBE_MS);
    expect([calls.length, calls[0]?.isHungUp, leads]).toEqual([2, false, ["/run/1"]]);
    await comesUp(calls[1]);
    calls[0]?.ends();
    expect([calls[0]?.isHungUp, leads]).toEqual([true, ["/run/1", "/run/2"]]);
    expect(states.at(-1)).toEqual({ kind: "up" });
  });

  it("keeps the first call where that was only slow", async () => {
    const { calls, line, silent, comesUp, pass, leads } = started();
    await comesUp();
    const answer = Promise.withResolvers<boolean>();
    silent.set("/run/1", answer.promise);
    line.check();
    await pass(PROBE_MS);
    answer.resolve(true);
    await settled();
    expect([calls[0]?.isHungUp, calls[1]?.isHungUp, leads]).toEqual([false, true, ["/run/1"]]);
  });

  it("hangs up as it is closed, and calls no more", async () => {
    const { calls, line, comesUp, last, pass, leads } = started();
    await comesUp();
    line.close();
    last().ends();
    line.check();
    await pass(ASLEEP_PAUSE_MS);
    expect([calls.length, last().isHungUp, line.pass(), leads.at(-1)]).toEqual([
      1,
      true,
      null,
      null,
    ]);
  });
});

const why = (how: Partial<Ended>) => whyEnded({ ...LOST, complaint: "", ...how }, "Mac");

describe("why a call ended", () => {
  it("is what ssh said last, as one line of text", () => {
    const complaint = `Warning: a\r\nme@mac: \u001b[1mPermission denied\u0007 (publickey).\r\n`;
    expect(why({ complaint })).toBe("me@mac: [1mPermission denied (publickey).");
    expect(why({ complaint: "a".repeat(4_000) })).toHaveLength(300);
  });

  it("is never that a forward of the person's own found its port taken", () => {
    const own =
      "bind [127.0.0.1]:7900: Address already in use\r\n" +
      "channel_setup_fwd_listener_tcpip: cannot listen to port: 7900\r\n" +
      "Could not request local forwarding.\r\n";
    expect(why({ complaint: own })).toBe("The connection to Mac ended.");
    expect(why({ complaint: `Host key verification failed.\r\n${own}` })).toBe(
      "Host key verification failed.",
    );
  });

  it("tells what is missing, here and there", () => {
    expect([why({ code: null, isMissing: true }), why({ code: 127 }), why({ code: 2 })]).toEqual([
      "ssh isn't installed on this computer.",
      "Bazhen wasn't found on Mac. Install it there first.",
      "Bazhen on Mac is older than this app. Update it there.",
    ]);
  });
});

describe("the name a line speaks of", () => {
  it("is the one the person gave last", () => {
    const { line, last, state } = started();
    line.rename("basement");
    last().ends({ code: 127, complaint: "" });
    expect(state()).toEqual({
      kind: "stopped",
      why: "Bazhen wasn't found on basement. Install it there first.",
      isRemoved: false,
    });
  });
});

describe("the first word with a computer", () => {
  it("is its greeting alone: the app doesn't say who it is", async () => {
    const { world, last } = fakeWorld();
    const answer = greetingOf("mac", world);
    last().prints("Welcome\n");
    last().says(greets({ name: "Mac" }));
    expect(await answer).toEqual({
      greeting: { daemonId: ID, port: 7900, name: "Mac", speaks: 1 },
    });
    expect([last().forward, last().heard, last().isHungUp]).toEqual([null, [], true]);
  });

  it("is why there is none", async () => {
    const lost = fakeWorld();
    const ended = greetingOf("mac", lost.world);
    lost.last().ends();
    const slow = fakeWorld();
    const late = greetingOf("mac", slow.world);
    await slow.pass(ANSWER_MS);
    const held = fakeWorld();
    const refused = greetingOf("mac", held.world);
    held.last().says({ refused: { code: "held_key", message: "Held." } });
    expect(await Promise.all([ended, late, refused])).toEqual([
      { why: "Connection closed." },
      { why: "It took too long to answer." },
      { why: "Held." },
    ]);
  });
});
