// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import {
  CONFIRMATION,
  changeRow,
  programRow,
  programsBody,
  refused,
} from "../../subjects/programs.fixture.ts";
import { fakeSubjects } from "../../subjects/subjects.fixture.ts";
import { Programs } from "./Programs.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

interface Approver {
  readonly on: boolean;
  readonly confirmed?: boolean;
}

/** The view of what needs the person, which says how the approver stands. */
const needsBody = ({ on, confirmed = true }: Approver) => ({
  fields: {
    closedCount: 0,
    openCount: 0,
    openings: [],
    unansweredAt: [],
    approverOn: on,
    approverConfirmed: confirmed,
  },
  lists: { open: [], closed: [] },
});

const SCRIPT = programRow({
  id: "approver",
  state: "confirmed",
  file: "~/bin/approver",
  confirmation: CONFIRMATION,
});

/**
 * Settings' programs over a daemon whose approver is as `is` says, which answers an action with
 * `answer`, in a browser `paired` or not.
 */
async function open(is: Approver, { paired = true, answer = (): unknown => ({}) } = {}) {
  const { confirmed = true } = is;
  const rows = confirmed
    ? [SCRIPT, programRow()]
    : [{ ...SCRIPT, state: "stopped" as const, confirmation: null }];
  const programs = programsBody(rows, [changeRow({ name: "approver" })], { mayAct: paired });
  const fake = fakeSubjects(answer, ({ view }) => ({
    body: view === "programs" ? programs : needsBody(is),
  }));
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  act(() => root.render(createElement(fake.Provide, null, createElement(Programs))));
  await act(() => new Promise((resolve) => setTimeout(resolve, 0)));
  const sub =
    fake.sent.flatMap((s) => (s.type === "open" && s.view === "needs_you" ? [s.sub] : [])).at(-1) ??
    -1;
  const isNow = (now: Approver) => act(() => fake.view(sub, needsBody(now)));
  const posts = () => fake.sent.flatMap((s) => (s.type === "act" ? [[s.path, s.body]] : []));
  return { isNow, posts };
}

const group = () => document.querySelector("[role=radiogroup][aria-label=Approver]");
const radios = () => [...(group()?.querySelectorAll("input") ?? [])];

/** Each choice of the switch, with what it is: chosen, and whether it can't be pressed. */
const choices = () =>
  radios().map((radio) => [
    radio.closest("label")?.textContent,
    radio.checked ? "chosen" : "",
    radio.disabled ? "disabled" : "",
  ]);

/** The words that describe the switch, by the id it names. */
const described = () =>
  document.getElementById(group()?.getAttribute("aria-describedby") ?? "")?.textContent;

const press = (name: "On" | "Off") =>
  act(async () =>
    radios()
      .find((radio) => radio.closest("label")?.textContent === name)
      ?.click(),
  );

const alerts = () => [...document.querySelectorAll("[role=alert]")].map((el) => el.textContent);

/** The daemon's own no, in its words. */
const saysNo = () => Promise.reject(refused("forbidden", "pair it first"));

/** No word back from the daemon, which may have done what it was asked. */
const lost = () =>
  Promise.reject(
    Object.assign(new Error("couldn't reach the daemon"), {
      problem: { code: null, message: "couldn't reach the daemon", retryable: true },
    }),
  );

const OFF = [
  ["Off", "chosen", ""],
  ["On", "", ""],
];
const ON = [
  ["Off", "", ""],
  ["On", "chosen", ""],
];

describe("the approver in Settings", () => {
  it("has its switch and its script in a section of its own, over the other programs", async () => {
    await open({ on: false });
    const sections = [...document.querySelectorAll("section")].map((section) => [
      section.querySelector("h2")?.textContent,
      section.contains(group()),
      [...section.querySelectorAll("button")].map((b) => b.getAttribute("aria-label")),
    ]);
    expect(sections).toEqual([
      ["Approver", true, ["Read, approver", "Try, approver", "Stop, approver"]],
      ["Programs", false, ["Read and confirm, notify"]],
    ]);
  });

  it("shows whether it is on, as that changes", async () => {
    const { isNow } = await open({ on: false });
    const before = choices();
    isNow({ on: true });
    expect([before, choices(), described()]).toEqual([OFF, ON, undefined]);
  });

  it("has no switch while it is off and no script is confirmed, but does once one is", async () => {
    const { isNow } = await open({ on: false, confirmed: false });
    const before = group();
    isNow({ on: false });
    expect([before, choices()]).toEqual([null, OFF]);
  });

  it("says that nothing is answered while it is on and no script is confirmed", async () => {
    await open({ on: true, confirmed: false });
    expect([choices(), described()]).toEqual([
      ON,
      "No script is confirmed, so nothing is answered.",
    ]);
  });

  it("asks the daemon to switch it, and shows the change only once the daemon does", async () => {
    const { posts, isNow } = await open({ on: false });
    await press("On");
    const asked = choices();
    isNow({ on: true });
    await press("Off");
    expect([asked, posts()]).toEqual([
      OFF,
      [
        ["/v1/approver", { on: true }],
        ["/v1/approver", { on: false }],
      ],
    ]);
  });

  it("can only be turned off in a browser that isn't paired, and says so", async () => {
    const { posts, isNow } = await open({ on: true }, { paired: false });
    const on = [choices(), described()];
    await press("Off");
    isNow({ on: false });
    expect([on, posts(), choices(), described()]).toEqual([
      [ON, "Once off, only a paired browser can turn it on again."],
      [["/v1/approver", { on: false }]],
      [
        ["Off", "chosen", ""],
        ["On", "", "disabled"],
      ],
      "Only a paired browser can turn the approver on.",
    ]);
  });

  it("asks a browser that isn't paired to pair once, and never says it can change nothing here", async () => {
    await open({ on: true }, { paired: false });
    const pairs = [...document.querySelectorAll("button")].filter(
      (button) => button.textContent === "Pair this browser",
    );
    expect(pairs).toHaveLength(1);
    expect(document.body.textContent).not.toContain(
      "Only a paired browser can confirm or change what is here.",
    );
  });

  it("says it is still on, and why, when the daemon refuses to turn it off", async () => {
    await open({ on: true }, { answer: saysNo });
    await press("Off");
    expect([choices(), alerts()]).toEqual([ON, ["The approver is still on: pair it first"]]);
  });

  it("says it isn't known whether it went off when no word came back, until it is seen off", async () => {
    const { isNow } = await open({ on: true }, { answer: lost });
    await press("Off");
    const said = alerts();
    isNow({ on: false });
    expect([said, alerts()]).toEqual([
      ["It isn't known whether the approver went off: couldn't reach the daemon"],
      [],
    ]);
  });

  it("hands focus to its heading as turning it off takes the switch away", async () => {
    const { isNow } = await open({ on: true, confirmed: false });
    act(() => radios()[1]?.focus());
    const held = group()?.contains(document.activeElement);
    isNow({ on: false, confirmed: false });
    expect([held, group(), document.activeElement?.textContent]).toEqual([true, null, "Approver"]);
  });
});
