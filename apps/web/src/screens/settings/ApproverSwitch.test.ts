// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { fakeSubjects, refused } from "../../subjects/subjects.fixture.ts";
import { Approver as Part } from "./Approver.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

interface Approver {
  readonly on: boolean;
  /** Whose rules it answers by. */
  readonly by?: "bazhen_rules" | "user_rules";
  /** The harness that answers; left out as an older daemon does. */
  readonly harness?: "claude-code" | "codex";
  /** Why the person's own rules can't be used. */
  readonly problem?: string;
}

/** The view of what needs the person, which says how the approver stands. */
const needsBody = ({ on, by = "bazhen_rules", harness, problem }: Approver) => ({
  fields: {
    closedCount: 0,
    openCount: 0,
    openings: [],
    unansweredAt: [],
    approverOn: on,
    approverBy: by,
    approverFile: "~/.config/bazhen/prompts/approver.md",
    ...(harness === undefined ? {} : { approverHarness: harness }),
    ...(problem === undefined ? {} : { approverProblem: problem }),
  },
  lists: { open: [], closed: [] },
});

/**
 * The approver's part of Settings over a daemon whose approver is as `is` says, which answers an
 * action with `answer`.
 */
async function open(is: Approver, { answer = (): unknown => ({}) } = {}) {
  const fake = fakeSubjects(answer, () => ({ body: needsBody(is) }));
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  act(() => root.render(createElement(fake.Provide, null, createElement(Part))));
  await act(() => new Promise((resolve) => setTimeout(resolve, 0)));
  const sub =
    fake.sent.flatMap((s) => (s.type === "open" && s.view === "needs_you" ? [s.sub] : [])).at(-1) ??
    -1;
  const isNow = (now: Approver) => act(() => fake.view(sub, needsBody(now)));
  const posts = () => fake.sent.flatMap((s) => (s.type === "act" ? [[s.path, s.body]] : []));
  return { isNow, posts };
}

const toggle = () => document.querySelector<HTMLInputElement>("[role=switch]");

/** What the switch is, and whether it can't be pressed. */
const state = () => [toggle()?.checked === true ? "on" : "off", toggle()?.disabled];

/** The words that describe the switch, by the id it names. */
const described = () =>
  document.getElementById(toggle()?.getAttribute("aria-describedby") ?? "")?.textContent;

const press = () => act(async () => toggle()?.click());

/** What answers, as the approver's section heads it, and the button that tries it. */
const around = () => toggle()?.closest("section");
const headings = () =>
  [...(around()?.querySelectorAll(".settings-entry h3") ?? [])].map((h) => h.textContent);
const tryButton = () =>
  [...(around()?.querySelectorAll("button") ?? [])].find((b) => b.textContent === "Try");

const alerts = () => [...document.querySelectorAll("[role=alert]")].map((el) => el.textContent);

/** The daemon's own no, in its words. */
const saysNo = () => Promise.reject(refused("forbidden", "pair it first"));

/** A Try while another goes on. */
const isBusy = () => Promise.reject(refused("conflict", "the approver is already running"));

/** No word back from the daemon, which may have done what it was asked. */
const lost = () =>
  Promise.reject(
    Object.assign(new Error("couldn't reach the daemon"), {
      problem: { code: null, message: "couldn't reach the daemon", retryable: true },
    }),
  );

const OFF = ["off", false];
const ON = ["on", false];

describe("the approver in Settings", () => {
  it("has its switch in a section of its own", async () => {
    await open({ on: false });
    const sections = [...document.querySelectorAll("section")].map((section) => [
      section.querySelector("h2")?.textContent,
      section.contains(toggle()),
      [...section.querySelectorAll("button")].map((b) => b.getAttribute("aria-label")),
    ]);
    expect(sections).toEqual([["Approver", true, ["Try, Claude Code, by Bazhen's rules"]]]);
  });

  it("shows whether it is on, as that changes", async () => {
    const { isNow } = await open({ on: false });
    const before = state();
    isNow({ on: true });
    expect([before, state(), described()]).toEqual([OFF, ON, undefined]);
  });

  it("says whose rules it answers by, beside its switch", async () => {
    const seen = [];
    for (const by of ["bazhen_rules", "user_rules"] as const) {
      await open({ on: false, by });
      seen.push([headings(), state(), described()]);
      document.body.replaceChildren();
    }
    expect(seen).toEqual([
      [["Claude Code, by Bazhen's rules"], OFF, undefined],
      [["Claude Code, by your approver.md"], OFF, undefined],
    ]);
  });

  it("names Codex where that is the approver, whose account it uses and what else it reads", async () => {
    await open({ on: true, by: "user_rules", harness: "codex" });
    expect([headings(), tryButton()?.getAttribute("aria-label")]).toEqual([
      ["Codex, by your approver.md"],
      "Try, Codex, by your approver.md",
    ]);
    expect(around()?.textContent).toContain(
      "Each request is a call to Codex on your account. Try asks about a sample one. " +
        "Codex also reads the AGENTS.md in its home folder.",
    );
  });

  it("says why the person's rules can't be used, that requests come to them, and offers no Try", async () => {
    const problem = "prompts/approver.md can't be used: it is empty";
    await open({ on: true, by: "user_rules", problem });
    expect([headings(), alerts(), tryButton()]).toEqual([
      ["Claude Code, by your approver.md"],
      [`${problem}. Requests come to you.`],
      undefined,
    ]);
  });

  it("tries it once pressed, saying first that each request is a call", async () => {
    const ran = { exitCode: 0, problem: null, stdout: "yes\nit only lists", stderr: "" };
    const { posts } = await open({ on: false, by: "bazhen_rules" }, { answer: () => ran });
    const said = document.body.textContent?.includes(
      "Each request is a call to Claude on your account. Try asks about a sample one.",
    );
    const before = posts();
    await act(async () => tryButton()?.click());
    expect([
      said,
      before,
      posts(),
      document.querySelector("[role=group][aria-label=Output]")?.textContent,
    ]).toEqual([true, [], [["/v1/approver/try", {}]], ran.stdout]);
  });

  it("shows how a try ended and what it printed", async () => {
    const ran = { exitCode: 3, problem: null, stdout: "one\n", stderr: "two\n" };
    await open({ on: true }, { answer: () => ran });
    await act(async () => tryButton()?.click());
    const printed = [...document.querySelectorAll("[role=group]")];
    expect([
      [...document.querySelectorAll("[role=status]")].map((el) => el.textContent),
      printed.map((el) => [el.getAttribute("aria-label"), el.textContent]),
    ]).toEqual([
      ["It ran and ended with exit code 3."],
      [
        ["Output", "one\n"],
        ["Errors", "two\n"],
      ],
    ]);
  });

  it("says why a try was refused", async () => {
    await open({ on: true }, { answer: isBusy });
    await act(async () => tryButton()?.click());
    expect(alerts()).toEqual(["the approver is already running"]);
  });

  it("says which file holds rules of the person's own, where there is none yet", async () => {
    await open({ on: false, by: "bazhen_rules" });
    expect(around()?.textContent).toContain(
      "To use rules of your own, write ~/.config/bazhen/prompts/approver.md. bazhen docs approver says how.",
    );
  });

  it("asks the daemon to switch it, and shows the change only once the daemon does", async () => {
    const { posts, isNow } = await open({ on: false });
    await press();
    const asked = state();
    isNow({ on: true });
    await press();
    expect([asked, posts()]).toEqual([
      OFF,
      [
        ["/v1/approver", { on: true }],
        ["/v1/approver", { on: false }],
      ],
    ]);
  });

  it("says it is still on, and why, when the daemon refuses to turn it off", async () => {
    await open({ on: true }, { answer: saysNo });
    await press();
    expect([state(), alerts()]).toEqual([ON, ["The approver is still on: pair it first"]]);
  });

  it("says it isn't known whether it went off when no word came back, until it is seen off", async () => {
    const { isNow } = await open({ on: true }, { answer: lost });
    await press();
    const said = alerts();
    isNow({ on: false });
    expect([said, alerts()]).toEqual([
      ["It isn't known whether the approver went off: couldn't reach the daemon"],
      [],
    ]);
  });
});
