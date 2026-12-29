// @vitest-environment happy-dom
import type { ViewBody } from "@bazhen/protocol/web";
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { desktopComputer, desktopComputers, fakeBridge } from "../../host/app-computers.fixture.ts";
import { appComputers } from "../../host/app-computers.ts";
import type { DesktopAnswer, DesktopComputer } from "../../host/desktop-bridge.ts";
import { HostContext } from "../../host/hooks.ts";
import { fakeHost } from "../../host/host.fixture.ts";
import {
  byItself,
  computerRow,
  computersBody,
  heldRow,
  turnedAwayRow,
} from "../../subjects/computers.fixture.ts";
import { fakeSubjects, wireId } from "../../subjects/subjects.fixture.ts";
import { OtherComputers } from "./OtherComputers.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 0)));

const ID = wireId("host", 1);
const PATH = `/v1/computers/${ID}`;
/** The computer of `computerRow`, as the app has it. */
const MAC = desktopComputer(ID, { name: "Mac", destination: "my-mac" });

interface Over {
  /** What the app has; none in a browser. */
  readonly others?: readonly DesktopComputer[];
  /** What each action answers. */
  readonly answer?: (path: string) => unknown;
  readonly app?: (asked: readonly unknown[]) => DesktopAnswer;
}

/** The section over a daemon that serves `body`; answers what the page had the daemon do. */
async function open(body: ViewBody, { others, answer, app }: Over = {}) {
  const fake = fakeSubjects(answer, () => ({ body }));
  const computers =
    others === undefined ? null : appComputers(fakeBridge(desktopComputers(...others), app).bridge);
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const section = createElement(fake.Provide, null, createElement(OtherComputers));
  const host = { ...fakeHost().host, computers };
  act(() => root.render(createElement(HostContext, { value: host }, section)));
  await settle();
  return () => fake.sent.flatMap((sent) => (sent.type === "act" ? [[sent.path, sent.body]] : []));
}

const nameOf = (one: Element) => one.getAttribute("aria-label") ?? one.textContent;
const buttons = () => [...document.querySelectorAll("button")].map(nameOf);
const press = async (name: string) => {
  const found = [...document.querySelectorAll("button")].find((one) => nameOf(one) === name);
  act(() => found?.click());
  await settle();
};
const switches = () => [...document.querySelectorAll<HTMLInputElement>("[role=switch]")];
/** Each switch as it is drawn, with no words where it can be pressed. */
const drawn = () =>
  switches().map((one) => `${one.checked ? "on" : "off"}${one.disabled ? ", held" : ""}`);
const flip = async (at = 0) => {
  act(() => switches()[at]?.click());
  await settle();
};
/** Has the person type `value` in the field `at` of Mac's Edit, and save it. */
const edits = async (at: number, value: string) => {
  await press("Edit Mac");
  const input = document.querySelectorAll<HTMLInputElement>("form input")[at];
  act(() => {
    Reflect.set(HTMLInputElement.prototype, "value", value, input);
    input?.dispatchEvent(new Event("input", { bubbles: true }));
  });
  act(() => {
    const submit = new Event("submit", { bubbles: true, cancelable: true });
    document.querySelector("form")?.dispatchEvent(submit);
  });
  await settle();
};
const under = () => [...document.querySelectorAll(".computer-messages")].map(saysIn);
/** What stands under a switch. */
const saysIn = (one: Element) => [...one.querySelectorAll("p")].map((line) => line.textContent);
const headings = () => [...document.querySelectorAll("h2, h3")].map((one) => one.textContent);
const question = () => document.querySelector("[role=alertdialog]")?.textContent;
const alerts = () => [...document.querySelectorAll("[role=alert]")].map((el) => el.textContent);
const focused = () => document.activeElement?.textContent;

/** What an action answers that failed with `code`, or with none where no answer came. */
const failing = (code: string | null, message: string) => () =>
  Promise.reject(
    Object.assign(new Error(message), { problem: { code, message, retryable: false } }),
  );

describe("messages with a computer of the app", () => {
  it("are off until the person turns them on, by the ssh and the name they see", async () => {
    const acted = await open(computersBody([]), { others: [MAC] });
    expect([drawn(), under()]).toEqual([["off"], [[]]]);
    await flip();
    expect(acted()).toEqual([[`${PATH}/connect`, { ssh: "my-mac", name: "Mac" }]]);
    // The daemon hasn't said so yet.
    expect(drawn()).toEqual(["off"]);
  });

  it("are on where the daemon says so, whatever the two call it, and go off by one press", async () => {
    const row = computerRow({ name: "studio" });
    const acted = await open(computersBody([{ ...row, ssh: "my-mac" }]), { others: [MAC] });
    expect([drawn(), under(), headings()]).toEqual([
      ["on"],
      [["Agents write to it as studio."]],
      ["Computers"],
    ]);
    await flip();
    expect([question(), acted()]).toEqual([undefined, [[`${PATH}/disconnect`, {}]]]);
  });

  it("ask before what waits is given up", async () => {
    const acted = await open(computersBody([heldRow("unreachable", { waiting: 2 })]), {
      others: [MAC],
    });
    expect(under()).toEqual([
      ["Can't be reached. It may be off or asleep. 2 messages wait for it."],
    ]);
    await flip();
    expect([acted(), question()]).toEqual([
      [],
      expect.stringContaining(
        "Turn off messages with Mac?The 2 messages that wait for it are given up",
      ),
    ]);
    expect(question()).not.toContain("desktop app");
    await press("Turn off");
    expect(acted()).toEqual([[`${PATH}/disconnect`, {}]]);
  });

  it("are tried again as the person presses it, where they can't get there", async () => {
    const acted = await open(computersBody([heldRow("not_running")]), { others: [MAC] });
    expect(under()).toEqual([["Bazhen isn't running on Mac."]]);
    await press("Try again, Mac");
    expect(acted()).toEqual([[`${PATH}/retry`, {}]]);
  });

  it("say which ssh they still go by where the app's is another, and take that one", async () => {
    const acted = await open(computersBody([computerRow({ ssh: "old-mac" })]), { others: [MAC] });
    expect(under()).toEqual([["Messages still go by ssh old-mac."]]);
    await press("Use ssh my-mac");
    expect(acted()).toEqual([[`${PATH}/change`, { ssh: "my-mac" }]]);
  });

  it("can't be turned off here where they were turned on there, unless it is gone", async () => {
    const theirs = byItself({ id: ID, name: "mac" });
    await open(computersBody([theirs]), { others: [MAC] });
    expect([drawn(), under()]).toEqual([["on, held"], [["Turned on at Mac. Turn it off there."]]]);
    document.body.replaceChildren();
    const acted = await open(computersBody([{ ...theirs, state: "away" }]), { others: [MAC] });
    expect([drawn(), under()]).toEqual([
      ["on"],
      [["Turned on at Mac, which isn't connected now."]],
    ]);
    await flip();
    expect(acted()).toEqual([[`${PATH}/disconnect`, {}]]);
  });

  it("have no switch while the computers are put in order", async () => {
    const box = desktopComputer("box");
    await open(computersBody([]), { others: [MAC, box] });
    const before = drawn().length;
    await press("Reorder");
    expect([before, drawn().length]).toEqual([2, 0]);
  });

  it("follow a new name alone, whatever ssh the app has, and say so where it isn't taken", async () => {
    const seen: unknown[] = [];
    const taken = failing("conflict", "another goes by that name here");
    for (const over of [{}, { answer: taken }]) {
      const acted = await open(computersBody([computerRow({ ssh: "old-mac" })]), {
        others: [MAC],
        ...over,
        app: () => ({ kind: "done" }),
      });
      await edits(0, "Work Mac");
      seen.push([acted(), alerts()]);
      for (const root of roots.splice(0)) act(() => root.unmount());
      document.body.replaceChildren();
    }
    const asked = [[`${PATH}/change`, { name: "Work Mac" }]];
    expect(seen).toEqual([
      [asked, []],
      [asked, ["Agents can't write to it as Work Mac: another goes by that name here"]],
    ]);
  });

  it("follow a changed ssh and name once the app took them, and only where they are on", async () => {
    const seen: unknown[] = [];
    for (const [rows, app] of [
      [[computerRow()], { kind: "done" }],
      [[computerRow()], { kind: "refused", why: "Another Bazhen answers there." }],
      [[], { kind: "done" }],
      [[byItself({ id: ID })], { kind: "done" }],
    ] as const) {
      const acted = await open(computersBody(rows), { others: [MAC], app: () => app });
      await edits(1, " new-mac ");
      seen.push(acted());
      for (const root of roots.splice(0)) act(() => root.unmount());
      document.body.replaceChildren();
    }
    expect(seen).toEqual([[[`${PATH}/change`, { ssh: "new-mac" }]], [], [], []]);
  });

  it("are said to end where the person removes a computer that has them on, and not else", async () => {
    const seen: (boolean | undefined)[] = [];
    for (const rows of [[computerRow()], []]) {
      await open(computersBody(rows), { others: [MAC] });
      await press("Edit Mac");
      await press("Remove computer…");
      seen.push(question()?.includes("Messages between the agents there and here end too."));
      for (const root of roots.splice(0)) act(() => root.unmount());
      document.body.replaceChildren();
    }
    expect(seen).toEqual([true, false]);
  });
});

describe("what keeps ssh out", () => {
  const KEY = "Permission denied (publickey).";
  const out = heldRow("not_let_in", { said: KEY });
  const helps = async (row: typeof out, others?: readonly DesktopComputer[]) => {
    await open(computersBody([row]), others === undefined ? {} : { others });
    const [[, help] = []] = under();
    for (const root of roots.splice(0)) act(() => root.unmount());
    document.body.replaceChildren();
    return help;
  };

  it("is that Bazhen may not know the key's program, where the app gets in by the same ssh", async () => {
    expect(await helps(out, [MAC])).toBe(
      "The app gets in there, but Bazhen, which carries the messages, doesn't. It may not know the program that holds your key. Run bazhen env refresh in a terminal app where ssh my-mac gets in, then press Try again.",
    );
  });

  it("is the key itself where the app is out too, or goes by another ssh", async () => {
    const key =
      "In a terminal, ssh-add unlocks a key that has a passphrase, and ssh-copy-id my-mac has that computer let your key in.";
    expect(await helps(out, [{ ...MAC, isAway: true }])).toBe(key);
    expect(await helps(out, [{ ...MAC, destination: "other" }])).toBe(key);
    // A browser can't compare.
    expect(await helps(out)).toBe(
      `${key} If ssh my-mac gets in from a terminal on this computer, run bazhen env refresh there.`,
    );
  });

  it("is the program that holds the key where ssh said that it refused", async () => {
    const said = 'signing failed for ED25519 "id" from agent: agent refused operation';
    expect(await helps({ ...out, said }, [MAC])).toBe(
      "The program that holds your key refused. Allow it there, then press Try again.",
    );
  });
});

describe("computers that aren't in this app", () => {
  it("stand below those that are, in a list of their own", async () => {
    await open(computersBody([computerRow(), byItself()], [turnedAwayRow()]), { others: [MAC] });
    expect([headings(), drawn(), under()]).toEqual([
      ["Computers", "Not in this app", "Not let in"],
      ["on", "on, held"],
      [[], ["Turned on at laptop. Turn it off there."]],
    ]);
  });

  it("are all a browser has, which can turn one off once told that it can't turn it on", async () => {
    const acted = await open(computersBody([computerRow()]));
    expect([headings(), buttons(), drawn()]).toEqual([["Computers"], [], ["on"]]);
    await flip();
    expect([acted(), question()]).toEqual([
      [],
      expect.stringContaining("To turn it on again, use the desktop app."),
    ]);
    await press("Turn off");
    expect([acted(), focused()]).toEqual([[[`${PATH}/disconnect`, {}]], "Computers"]);
  });

  it("aren't there in a browser where there are none", async () => {
    await open(computersBody([]));
    expect(headings()).toEqual([]);
  });

  it("can only be looked at from a device that isn't paired", async () => {
    await open(computersBody([heldRow("unreachable")], [], { mayAct: false }));
    expect([drawn(), buttons(), document.body.textContent]).toEqual([
      ["on, held"],
      [],
      expect.stringContaining("Only a paired device can turn messages on and off."),
    ]);
  });

  it("are drawn as text, whatever another computer says of itself", async () => {
    const host = "<img src=x>";
    await open(computersBody([byItself({ name: null, host })], [turnedAwayRow({ host })]));
    expect([document.querySelector("img"), document.body.textContent]).toEqual([
      null,
      expect.stringMatching(/<img src=x>.*laptop, on <img src=x>/),
    ]);
  });
});

it("says why a press did nothing, and that nobody knows where no answer came", async () => {
  const seen: (string | null)[][] = [];
  for (const answer of [
    failing("conflict", "another computer goes by that name here"),
    failing(null, "couldn't reach the daemon"),
  ]) {
    await open(computersBody([]), { others: [MAC], answer });
    await flip();
    seen.push(alerts());
    for (const root of roots.splice(0)) act(() => root.unmount());
    document.body.replaceChildren();
  }
  expect(seen).toEqual([
    ["Nothing was changed: another computer goes by that name here"],
    ["It isn't known whether that worked: couldn't reach the daemon"],
  ]);
});
