import { describe, expect, it } from "vitest";
import { LEAD, presetDefinition, presetsAnswer } from "./presets.fixture.ts";
import { fakeStores } from "./stores.fixture.ts";

const WORKER = presetDefinition("worker");
const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

/** The page's presets, none read yet, each read answered by the next of `answers`: null refuses it. */
function open(...answers: unknown[]) {
  const answer = () => answers.shift() ?? Promise.reject(new Error("busy"));
  const { stores, reads } = fakeStores(answer, undefined, true, null);
  const seen: string[] = [];
  const said = () => {
    const now = stores.presets.current();
    return now.status === "ready" ? now.presets.map(({ key }) => key).join(" ") : now.status;
  };
  stores.presets.watch(() => seen.push(said()));
  return { presets: stores.presets, reads, seen };
}

describe("the page's roles", () => {
  it("are loading until read, and again once a failed read is tried again", async () => {
    const { presets, seen } = open(null, presetsAnswer([LEAD]));
    const first = presets.current().status;
    presets.read();
    await settle();
    presets.read();
    await settle();
    expect([first, ...seen]).toEqual(["loading", "failed", "loading", "lead"]);
  });

  it("stay as read while they are read again, and if that fails", async () => {
    const { presets, seen } = open(presetsAnswer([LEAD]), null);
    presets.read();
    await settle();
    presets.read();
    await settle();
    expect(seen).toEqual(["lead"]);
  });

  it("are read whole from a daemon that lists roles by less than this page, or by more", async () => {
    const { priority: _priority, icon: _icon, color: _color, ...older } = WORKER;
    const newer = { ...WORKER, priority: 5, icon: "rocket", color: "teal", badge: "new" };
    const { presets } = open({ ...presetsAnswer([]), presets: [older, newer] });
    presets.read();
    await settle();
    const { badge: _badge, ...known } = newer;
    expect(presets.current()).toMatchObject({ status: "ready", presets: [WORKER, known] });
  });

  it("wake nothing when read again unchanged, so no line is drawn again", async () => {
    const { presets, seen } = open(presetsAnswer([LEAD]), presetsAnswer([{ ...LEAD }]));
    presets.read();
    await settle();
    const before = presets.current();
    presets.read();
    await settle();
    expect([seen.length, presets.current() === before]).toEqual([1, true]);
  });

  it("are those of the newest read, whichever answers last", async () => {
    const slow = Promise.withResolvers<unknown>();
    const { presets, reads, seen } = open(slow.promise, presetsAnswer([LEAD, WORKER]));
    presets.read();
    await settle();
    presets.read();
    await settle();
    slow.resolve(presetsAnswer([WORKER]));
    await settle();
    expect([reads.map((read) => read?.signal?.aborted), seen]).toEqual([
      [true, false],
      ["lead worker"],
    ]);
  });
});
