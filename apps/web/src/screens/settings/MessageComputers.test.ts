// @vitest-environment happy-dom
import type { ViewBody } from "@bazhen/protocol/web";
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import {
  byItself,
  computerRow,
  computersBody,
  heldRow,
  turnedAwayRow,
} from "../../subjects/computers.fixture.ts";
import { fakeSubjects, wireId } from "../../subjects/subjects.fixture.ts";
import { fakeHost } from "../../host/host.fixture.ts";
import { HostContext } from "../../host/hooks.ts";
import type { Host } from "../../host/host.ts";
import { MessageComputers } from "./MessageComputers.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 0)));

/** The section over a daemon that serves `body`, and answers each action with `answer`. */
async function open(
  body: ViewBody,
  answer?: (path: string) => unknown,
  host: Host = fakeHost().host,
) {
  const fake = fakeSubjects(answer, () => ({ body }));
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const section = createElement(fake.Provide, null, createElement(MessageComputers));
  act(() => root.render(createElement(HostContext, { value: host }, section)));
  await settle();
  return () => fake.sent.flatMap((sent) => (sent.type === "act" ? [[sent.path, sent.body]] : []));
}

const buttons = () =>
  [...document.querySelectorAll("button")].map(
    (button) => button.getAttribute("aria-label") ?? button.textContent,
  );
const press = async (name: string) => {
  const found = [...document.querySelectorAll("button")].find(
    (button) => (button.getAttribute("aria-label") ?? button.textContent) === name,
  );
  act(() => found?.click());
  await settle();
};
const said = () => [...document.querySelectorAll(".program")].map((row) => row.textContent);
const alerts = () => [...document.querySelectorAll("[role=alert]")].map((el) => el.textContent);

const connected = computerRow({ state: "connected", isConnectedTo: true });

/** What makes an entry nothing answered at yet one where the computer `n`, known here, does. */
const answers = (n: number) => ({
  computerId: null,
  host: null,
  instead: { id: wireId("host", n), name: "dev", host: "dev.local" },
});

/** What an action answers that failed with `code`, or with none where no answer came. */
const failing = (code: string | null, message: string) => () =>
  Promise.reject(
    Object.assign(new Error(message), { problem: { code, message, retryable: false } }),
  );

describe("the other computers in Settings", () => {
  it("draws nothing when none is named and none connected by itself", async () => {
    await open(computersBody([]));
    expect(document.querySelector("section")).toBeNull();
  });

  it("offers for each computer only what can be done with it", async () => {
    await open(
      computersBody([
        computerRow({ name: "new" }),
        computerRow({ name: "changed", state: "changed", isConnectedTo: true }),
        computerRow({ name: "wrong", ssh: null, state: "unusable", problem: "ssh is missing" }),
        computerRow({ name: "dialled", state: "connecting", isConnectedTo: true }),
        { ...connected, name: "up" },
        heldRow("unreachable", { name: "off" }),
        byItself({ name: "theirs" }),
        byItself({ id: wireId("host", 4), name: "gone", state: "away" }),
      ]),
    );
    expect(buttons()).toEqual([
      "Connect, new",
      "Connect, changed",
      "Disconnect, changed",
      "Disconnect, dialled",
      "Disconnect, up",
      "Try again, off",
      "Disconnect, off",
      "Forget, gone",
    ]);
  });

  it("offers nothing to a device that may only look, and says why", async () => {
    await open(computersBody([computerRow(), byItself({ state: "away" })], [], { mayAct: false }));
    expect([buttons(), document.body.textContent]).toEqual([
      [],
      expect.stringContaining("Only a paired device can change these."),
    ]);
  });

  it("connects one by the ssh the person read, and accepts another Bazhen by its id", async () => {
    const instead = { id: wireId("host", 9), name: null, host: "mini.local" };
    const acted = await open(
      computersBody([
        computerRow(),
        heldRow("another_computer", { name: "mini", instead }),
        heldRow("unreachable", { name: "off" }),
      ]),
    );
    await press("Connect, mac");
    await press("Accept, mini");
    await press("Try again, off");
    expect(acted()).toEqual([
      ["/v1/computers/mac/connect", { ssh: "my-mac" }],
      ["/v1/computers/mini/connect", { ssh: "my-mini", accepts: instead.id }],
      ["/v1/computers/off/retry", {}],
    ]);
  });

  it("says which other one the computer at an entry says it is, and accepts it by one press", async () => {
    const dev = computerRow({
      name: "dev",
      state: "connected",
      isConnectedTo: true,
      computerId: wireId("host", 5),
    });
    const acted = await open(
      computersBody([
        dev,
        heldRow("another_computer", { name: "mac", ...answers(5) }),
        heldRow("another_computer", { name: "mini", ...answers(2) }),
        heldRow("another_computer", { name: "old", ...answers(8) }),
        byItself(),
      ]),
    );
    await press("Accept, mac");
    const [, mac, mini, old] = said();
    expect(mac).toContain(
      "The computer that answers there says it is dev, which you connected already.If they are one computer, press Accept, or take one of the two out of config.toml. If they are two, don't: this one would then get dev's messages.",
    );
    expect(mini).toContain(
      "says it is laptop, which connects to this one by itself.If they are one computer, press Accept. If they are two, don't: this one would then get laptop's messages.",
    );
    expect(old).toContain(
      "says it is one Bazhen here knew already.That one is dev, on dev.local. Accept it if it is the one you mean.",
    );
    expect(acted()).toEqual([
      ["/v1/computers/mac/connect", { ssh: "my-mac", accepts: wireId("host", 5) }],
    ]);
  });

  it("asks before it lets go of one that messages wait for, and not otherwise", async () => {
    const waited = heldRow("unreachable", { name: "studio", waiting: 2 });
    const acted = await open(computersBody([connected, waited, byItself({ state: "away" })]));
    await press("Disconnect, mac");
    await press("Forget, laptop");
    await press("Disconnect, studio");
    const before = acted().length;
    const asked = document.querySelector("[role=alertdialog]")?.textContent;
    await press("Disconnect");
    expect([before, asked, acted().map(([path]) => path)]).toEqual([
      2,
      expect.stringContaining("The 2 messages that wait for it are given up"),
      [
        "/v1/computers/mac/disconnect",
        `/v1/computers/${wireId("host", 2)}/forget`,
        "/v1/computers/studio/disconnect",
      ],
    ]);
  });

  it("says that ssh isn't let in, what ssh said, what to run, and when it tries again", async () => {
    await open(
      computersBody([
        heldRow("not_let_in", { waiting: 1, said: "Permission denied (publickey)." }),
      ]),
    );
    const [row] = said();
    for (const part of [
      "none of your keys is let in there",
      "ssh, or that computer, said: Permission denied (publickey).",
      "ssh-copy-id my-mac",
      "1 message waits for it.",
      "every 15 minutes, and at once when you press Try again",
    ]) {
      expect(row).toContain(part);
    }
  });

  it("draws what another computer says of itself as text", async () => {
    const instead = { id: wireId("host", 9), name: "<b>mac</b>", host: "<img src=x>" };
    await open(
      computersBody(
        [heldRow("another_computer", { instead })],
        [turnedAwayRow({ host: "<i>x</i>" })],
      ),
    );
    expect([document.querySelector("b, img, i"), said().join(" ")]).toEqual([
      null,
      expect.stringMatching(/<b>mac<\/b>, on <img src=x>.*laptop, on <i>x<\/i>/),
    ]);
  });

  it("says in the desktop app alone that the app's own computers are another list", async () => {
    const { host } = fakeHost();
    const seen: boolean[] = [];
    for (const on of ["browser", "desktop"] as const) {
      await open(computersBody([connected]), undefined, {
        ...host,
        platform: { ...host.platform, host: on },
      });
      seen.push(document.body.textContent.includes("This list is for messages alone"));
      document.body.replaceChildren();
    }
    expect(seen).toEqual([false, true]);
  });

  it("says why a press did nothing, and that nobody knows where no answer came", async () => {
    const seen: (string | null)[][] = [];
    for (const answer of [
      failing("conflict", "its entry changed"),
      failing(null, "couldn't reach the daemon"),
    ]) {
      await open(computersBody([computerRow()]), answer);
      await press("Connect, mac");
      seen.push(alerts());
      document.body.replaceChildren();
    }
    expect(seen).toEqual([
      ["Nothing was changed: its entry changed"],
      ["It isn't known whether that worked: couldn't reach the daemon"],
    ]);
  });
});
