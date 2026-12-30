import { describe, expect, it } from "vitest";
import { APP, desktopComputer, desktopComputers, fakeBridge } from "./app-computers.fixture.ts";
import { appComputers } from "./app-computers.ts";

const NONE = desktopComputers();
const ONE = desktopComputers(desktopComputer("box"));

describe("the computers of the desktop app", () => {
  it("are as the app told last, and whoever watches hears of each change until it stops", () => {
    const { bridge, tell } = fakeBridge(NONE);
    const computers = appComputers(bridge);
    const seen: unknown[] = [];
    const stop = computers.watch(() => seen.push(computers.current()));
    expect(computers.current()).toBe(NONE);
    tell(ONE);
    stop();
    tell(NONE);
    expect([seen, computers.current()]).toEqual([[ONE], NONE]);
  });

  it("hold what the person asked for in the app until a screen takes it", () => {
    const { bridge, open } = fakeBridge(ONE);
    const computers = appComputers(bridge);
    const seen: unknown[] = [];
    computers.watch(() => seen.push(computers.asked()));
    open({ what: "edit", id: "box" });
    computers.take();
    expect(seen).toEqual([{ what: "edit", id: "box" }, null]);
  });
});

describe("the version of the desktop app", () => {
  it("is told to whoever watches once the app said it", async () => {
    const app = appComputers(fakeBridge(NONE).bridge);
    const seen = [app.version()];
    app.watch(() => seen.push(app.version()));
    await Promise.resolve();
    expect(seen).toEqual([null, APP]);
  });

  it("isn't asked of an app from before it could say", async () => {
    let asks = 0;
    const appVersion = () => {
      asks += 1;
      return Promise.resolve(APP);
    };
    const app = appComputers({ ...fakeBridge(NONE).bridge, version: 1, appVersion });
    await Promise.resolve();
    expect([asks, app.version()]).toEqual([0, null]);
  });
});
