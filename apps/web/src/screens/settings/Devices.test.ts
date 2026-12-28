// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { HostContext } from "../../host/hooks.ts";
import { fakeHost } from "../../host/host.fixture.ts";
import type { Host } from "../../host/host.ts";
import { COMPUTER, EXPIRED, devicesAnswer, pairedDevice } from "../../subjects/devices.fixture.ts";
import type { Device } from "../../subjects/devices.ts";
import { refused } from "../../subjects/programs.fixture.ts";
import { fakeSubjects } from "../../subjects/subjects.fixture.ts";
import { Devices } from "./Devices.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 0)));
const texts = (selector: string) =>
  [...document.querySelectorAll(selector)].map((el) => el.textContent);
/** What it says of the desktop app. */
const ofTheApp = () => texts(".devices > p").filter((text) => text.includes("desktop app"));
const press = async (find: string) => {
  act(() => document.querySelector<HTMLElement>(find)?.click());
  await settle();
};
/** Presses the dialog's own button `name`. */
const answer = async (name: string) => {
  const buttons = [...document.querySelectorAll<HTMLElement>("[role=alertdialog] button")];
  act(() => buttons.find((button) => button.textContent === name)?.click());
  await settle();
};

const THIS = pairedDevice(2, { name: "Laptop" });
const PHONE = pairedDevice(1, { name: "Pixel" });

/**
 * The section in the browser that is `THIS`, over a daemon that holds `devices` and drops each it
 * removes, unless `how` answers instead.
 */
async function open(
  devices: readonly Device[],
  how: {
    list?: () => unknown;
    revoke?: () => unknown;
    where?: Host["platform"]["host"];
  } = {},
) {
  let held = devices;
  const list = () => devicesAnswer(held, THIS.id);
  const fake = fakeSubjects((path) => {
    if (path === "/v1/devices") return (how.list ?? list)();
    if (how.revoke !== undefined) return how.revoke();
    held = held.filter(({ id }) => path !== `/v1/devices/${id}/revoke`);
    return undefined;
  });
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const { host } = fakeHost("granted", how.where);
  const page = createElement(fake.Provide, null, createElement(Devices));
  act(() => root.render(createElement(HostContext, { value: host }, page)));
  await settle();
  const acted = () => fake.sent.flatMap((sent) => (sent.type === "act" ? [sent.path] : []));
  const holds = (next: readonly Device[]) => {
    held = next;
  };
  return { acted, holds };
}

describe("the paired devices in Settings", () => {
  it("lists each that can get in, the latest used first, and says which this one is", async () => {
    await open([THIS, PHONE]);
    expect(texts("h3")).toEqual(["Pixel", "Laptop This device"]);
  });

  it("says in the desktop app alone that its window is let in and isn't listed", async () => {
    const unlisted = () => devicesAnswer([PHONE], pairedDevice(9).id);
    await open([], { list: unlisted });
    await open([PHONE, THIS], { where: "desktop" });
    expect(ofTheApp()).toEqual([]);
    await open([], { list: unlisted, where: "desktop" });
    expect(ofTheApp()).toEqual([
      "This window is the desktop app. It gets in by itself, so it isn't in the list.",
    ]);
  });

  it("says where each paired from, and leaves that out where it isn't known", async () => {
    await open([PHONE, { ...THIS, origin: null }]);
    const paired = texts(".device-about p").filter((text) => text.startsWith("Paired"));
    expect(paired.map((text) => text.split(" at ")[1])).toEqual([
      "https://bazhen.example.com",
      undefined,
    ]);
  });

  it("says which is the desktop app on another computer, which never expires, and how it gets back in", async () => {
    await open([THIS, { ...PHONE, name: "PC", ...COMPUTER }]);
    const said = texts(".device-about p").filter((text) => text.startsWith("Desktop app"));
    await press('[aria-label="Remove, PC"]');
    expect([texts("h3"), texts("summary"), said, texts("[role=alertdialog] p")]).toEqual([
      ["PC", "Laptop This device"],
      [],
      ["Desktop app on another computer"],
      [
        "Its desktop app is signed out at once. To get back in, this computer must be added to it again.",
      ],
    ]);
  });

  it("keeps the expired ones apart, counted, each still to be removed", async () => {
    await open([THIS, { ...PHONE, ...EXPIRED }]);
    expect([
      texts(".devices > ul h3"),
      texts("summary"),
      texts("details h3"),
      document.querySelector("details button")?.getAttribute("aria-label"),
    ]).toEqual([["Laptop This device"], ["Expired (1)"], ["Pixel"], "Remove, Pixel"]);
  });

  it("asks before it removes one, then lists the rest with focus on the heading", async () => {
    const { acted } = await open([THIS, PHONE]);
    await press('[aria-label="Remove, Pixel"]');
    const asked = [texts("[role=alertdialog] h2"), acted()];
    await answer("Remove");
    expect([asked, acted(), texts("h3"), document.activeElement?.textContent]).toEqual([
      [["Remove Pixel?"], []],
      [`/v1/devices/${PHONE.id}/revoke`],
      ["Laptop This device"],
      "Devices",
    ]);
  });

  it("says that removing the one it is on signs this browser out", async () => {
    await open([THIS, PHONE]);
    await press('[aria-label="Remove, Laptop"]');
    expect([texts("[role=alertdialog] h2"), texts("[role=alertdialog] p")]).toEqual([
      ["Remove the device you are on?"],
      [
        "This is Laptop, the browser you are using now. It is signed out at once, and you need a new code from the computer Bazhen runs on to get back in.",
      ],
    ]);
  });

  it("says why one wasn't removed, and still lists it", async () => {
    await open([THIS, PHONE], {
      revoke: () => Promise.reject(refused("internal", "the disk is full")),
    });
    await press('[aria-label="Remove, Pixel"]');
    await answer("Remove");
    expect([texts("[role=alert]"), texts("h3")]).toEqual([
      ["It wasn't removed: the disk is full"],
      ["Pixel", "Laptop This device"],
    ]);
  });

  it("reads them again as the page comes back in sight", async () => {
    const { holds } = await open([THIS]);
    holds([THIS, PHONE]);
    act(() => void document.dispatchEvent(new Event("visibilitychange")));
    await settle();
    expect(texts("h3")).toEqual(["Pixel", "Laptop This device"]);
  });

  it("sends a browser that isn't paired to the terminal, as it is shown none", async () => {
    await open([], { list: () => Promise.reject(refused("forbidden", "not paired")) });
    expect([texts(".devices p"), texts("[role=alert]")]).toEqual([
      [
        "Only a paired browser can see and remove paired devices here, and this one isn't paired. In a terminal, bazhen devices lists them and bazhen devices pair prints a code to pair one.",
      ],
      [],
    ]);
  });

  it("has the desktop app opened again where it isn't let in, as an older one isn't", async () => {
    await open([], {
      list: () => Promise.reject(refused("forbidden", "not paired")),
      where: "desktop",
    });
    expect([texts(".devices p"), texts("[role=alert]")]).toEqual([
      [
        "Bazhen didn't let this app in by itself, so your devices can't be shown here. The app may be older than Bazhen: quit it and open it again. In a terminal, bazhen devices lists them too.",
      ],
      [],
    ]);
  });

  it("says that none is paired, and how to pair one", async () => {
    await open([]);
    expect(texts(".devices p")).toEqual([
      "No device is paired. A paired device can do anything you can here. To pair one, run bazhen devices pair in a terminal on the computer Bazhen runs on, and enter the code on the device.",
    ]);
  });

  it("says why they can't be shown", async () => {
    await open([], { list: () => Promise.reject(refused("internal", "the disk is full")) });
    expect(texts("[role=alert]")).toEqual(["Your devices can't be shown: the disk is full"]);
  });
});
