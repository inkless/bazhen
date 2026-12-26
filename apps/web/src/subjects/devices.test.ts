// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { EXPIRED, devicesAnswer, pairedDevice } from "./devices.fixture.ts";
import { useDevices } from "./devices.ts";
import { refused } from "./programs.fixture.ts";
import { fakeSubjects } from "./subjects.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

const [ONE, TWO, OLD] = [pairedDevice(1), pairedDevice(2), pairedDevice(3, EXPIRED)];
const listing = (...devices: readonly (typeof ONE)[]) => devicesAnswer(devices, ONE.id);

/** Draws what reads the devices, each request answered by the next of `replies`, or refused with it. */
async function reader(...replies: unknown[]) {
  const fake = fakeSubjects(() => {
    const next = replies.shift();
    return next instanceof Error ? Promise.reject(next) : next;
  });
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  const seen: ReturnType<typeof useDevices>[] = [];
  const Probe = () => {
    seen.push(useDevices());
    return null;
  };
  await act(async () => root.render(createElement(fake.Provide, null, createElement(Probe))));
  const said = () => {
    const { devices, failed } = seen.at(-1) ?? { devices: null, failed: null };
    const names = devices && [...devices.working, ...devices.expired].map(({ name }) => name);
    return [names, failed];
  };
  const up = () => act(async () => fake.up());
  /** Removes `TWO`; what it was refused with, or null. */
  const remove = async () => {
    let why: unknown = null;
    await act(async () => {
      await seen
        .at(-1)
        ?.remove(TWO.id)
        .catch((error: unknown) => (why = error));
    });
    return why;
  };
  return { said, up, remove };
}

const LOST = new Error("no answer");

describe("the paired devices", () => {
  it("are read again as the daemon is reached again, the expired ones last", async () => {
    const { said, up } = await reader(listing(ONE), listing(OLD, TWO, ONE));
    const first = said();
    await up();
    expect([first, said()]).toEqual([
      [["Phone 1"], null],
      [["Phone 1", "Phone 2", "Phone 3"], null],
    ]);
  });

  it("stay as last read while they can't be read again", async () => {
    const { said, up } = await reader(listing(ONE), LOST);
    await up();
    expect(said()).toEqual([["Phone 1"], { why: "no answer" }]);
  });

  it("are gone once this browser isn't a paired one", async () => {
    const { said, up } = await reader(listing(ONE), refused("forbidden", "not paired"));
    await up();
    expect(said()).toEqual([null, "unpaired"]);
  });

  it("aren't put back by an answer that comes after a later one", async () => {
    const late = Promise.withResolvers<unknown>();
    const { said, up } = await reader(late.promise, listing(ONE));
    await up();
    await act(async () => late.resolve(listing(ONE, TWO)));
    expect(said()).toEqual([["Phone 1"], null]);
  });

  it("are read again after a removal whose answer was lost, which still rejects", async () => {
    const { said, remove } = await reader(listing(ONE, TWO), LOST, listing(ONE));
    const why = await remove();
    expect([why, said()]).toEqual([LOST, [["Phone 1"], null]]);
  });
});
