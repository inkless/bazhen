// @vitest-environment happy-dom
import type { ViewBody } from "@bazhen/protocol/web";
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { fakeSubjects } from "../../subjects/subjects.fixture.ts";
import { Programs } from "./Programs.tsx";
import {
  ASKED,
  CONFIRMATION,
  changeRow,
  listRow,
  programRow,
  programsBody,
  refused,
} from "../../subjects/programs.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

const buttons = () =>
  [...document.querySelectorAll("button")].map(
    (b) => b.getAttribute("aria-label") ?? b.textContent,
  );

const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 0)));

/** The section over a daemon that serves `body`, and answers each action with `answer`. */
async function open(body: ViewBody, answer?: (path: string) => unknown) {
  const fake = fakeSubjects(answer, () => ({ body }));
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  act(() => root.render(createElement(fake.Provide, null, createElement(Programs))));
  await settle();
  const acted = () => fake.sent.flatMap((sent) => (sent.type === "act" ? [sent.path] : []));
  const serve = (next: ViewBody) => act(() => fake.view(1, next));
  return { acted, serve };
}

const names = () =>
  [...document.querySelectorAll("button")].map((b) => b.getAttribute("aria-label"));
const press = async (name: string) => {
  act(() => document.querySelector<HTMLElement>(`button[aria-label="${name}"]`)?.click());
  await settle();
};
const alerts = () => [...document.querySelectorAll("[role=alert]")].map((el) => el.textContent);
/** No word back from the daemon, which may have done what it was asked. */
const lost = () =>
  Promise.reject(
    Object.assign(new Error("couldn't reach the daemon"), {
      problem: { code: null, message: "couldn't reach the daemon", retryable: true },
    }),
  );
const confirmed = programRow({ state: "confirmed", confirmation: CONFIRMATION });

describe("the programs in Settings", () => {
  it("draws nothing when no program is named or was ever confirmed", async () => {
    await open(programsBody([]));
    expect(document.querySelector("section")).toBeNull();
  });

  it("stays while a confirmation is on record, though no program is named", async () => {
    await open(programsBody([], [changeRow({ stopped: true })]));
    expect(document.querySelector(".programs-changes")?.textContent).toContain(
      "notify stopped on Phone",
    );
  });

  it("offers Try and Stop only for a program with something confirmed", async () => {
    await open(
      programsBody([
        programRow(),
        { ...confirmed, id: "find" },
        { ...confirmed, id: "gone", state: "unnamed" },
      ]),
    );
    expect(names()).toEqual([
      "Read and confirm, notify",
      "Read, find",
      "Try, find",
      "Stop, find",
      "Try, gone",
      "Stop, gone",
    ]);
  });

  it("draws the list of who is asked apart from the programs, with what holds now and no Try", async () => {
    const list = listRow({ state: "changed", confirmation: CONFIRMATION });
    const changes = [changeRow({ name: "answers.toml" }), changeRow()];
    await open(programsBody([list, confirmed], changes, { asked: ASKED }));
    const sections = [...document.querySelectorAll("section")].map((section) => [
      section.querySelector("h2")?.textContent,
      section.textContent?.includes(ASKED),
      [...section.querySelectorAll("button")].map((b) => b.getAttribute("aria-label")),
      [...section.querySelectorAll("summary")].map((s) => s.textContent?.split(" ")[0]),
    ]);
    expect(sections).toEqual([
      [
        "Who is asked",
        true,
        ["Read the change, answers.toml", "Use the default, answers.toml"],
        ["answers.toml"],
      ],
      ["Programs", false, ["Read, notify", "Try, notify", "Stop, notify"], ["notify"]],
    ]);
  });

  it("names the default, not a stop, wherever a confirmed list is taken back", async () => {
    const list = listRow({ state: "confirmed", confirmation: CONFIRMATION });
    const changes = [changeRow({ name: "answers.toml", stopped: true })];
    await open(programsBody([list], changes, { asked: ASKED }), lost);
    await press("Use the default, answers.toml");
    expect(alerts()).toEqual([
      "It isn't known whether the default is used: couldn't reach the daemon",
    ]);
    const said = String(document.querySelector("section")?.textContent);
    expect([
      said.includes("press Use the default, then run"),
      said.includes("Default used again on Phone"),
      /stop/i.test(said),
      said.split("~/.config/bazhen/answers.toml").length - 1,
    ]).toEqual([true, true, false, 1]);
  });

  it("says who is asked and which file changes that, where there is no such file yet", async () => {
    await open(programsBody([], [], { asked: ASKED }));
    const said = [...document.querySelectorAll("p")].map((el) => el.textContent);
    expect([said, buttons()]).toEqual([
      [
        "What happens when an agent asks for permission.",
        ASKED,
        "To change it, write ~/.config/bazhen/answers.toml, then confirm it here. Bazhen's README says how.",
      ],
      [],
    ]);
  });

  it("asks a browser that isn't paired to pair once, above both", async () => {
    await open(programsBody([listRow(), confirmed], [], { mayAct: false }));
    expect(buttons()).toEqual(["Pair this browser", "Read, answers.toml", "Read, notify"]);
  });

  it("asks it once too where there is no list, and not at all with nothing to confirm", async () => {
    const asked = { mayAct: false, asked: ASKED };
    const { serve } = await open(programsBody([confirmed], [], asked));
    const one = buttons();
    serve(programsBody([], [], asked));
    expect([one, buttons()]).toEqual([["Pair this browser", "Read, notify"], []]);
  });

  it("says what is wrong with the whole table", async () => {
    await open(programsBody([], [], { problem: "programs isn't a table" }));
    expect(alerts()).toEqual([
      "The programs in config.toml can't be used: programs isn't a table.",
    ]);
  });

  it("shows how a try ended and what it printed", async () => {
    const ran = { exitCode: 3, problem: null, stdout: "one\n", stderr: "" };
    const { acted } = await open(programsBody([confirmed]), () => ran);
    await press("Try, notify");
    expect([
      acted(),
      document.querySelector("[role=status]")?.textContent,
      [...document.querySelectorAll("[role=group]")].map((el) => [
        el.getAttribute("aria-label"),
        el.textContent,
      ]),
    ]).toEqual([
      ["/v1/programs/notify/try"],
      "It ran and ended with exit code 3.",
      [["Output", "one\n"]],
    ]);
  });

  it("stops a program, and puts focus on the heading as the button goes", async () => {
    const { acted } = await open(programsBody([confirmed]), () => undefined);
    await press("Stop, notify");
    expect([acted(), document.activeElement?.textContent]).toEqual([
      ["/v1/programs/notify/stop"],
      "Programs",
    ]);
  });

  it("keeps a failed stop in sight when a try under way then ends well", async () => {
    const { promise, resolve } = Promise.withResolvers<unknown>();
    const answers = new Map<string, () => unknown>([
      ["/v1/programs/notify/try", () => promise],
      ["/v1/programs/notify/stop", () => Promise.reject(refused("internal", "the disk is full"))],
    ]);
    await open(programsBody([confirmed]), (path) => answers.get(path)?.());
    await press("Try, notify");
    await press("Stop, notify");
    resolve({ exitCode: 0, problem: null, stdout: "", stderr: "" });
    await settle();
    expect([alerts(), document.querySelector('[role="status"]')?.textContent]).toEqual([
      ["It wasn't stopped: the disk is full"],
      "It ran and ended well.",
    ]);
  });

  it("says it isn't known whether a program stopped when no answer came back", async () => {
    await open(programsBody([confirmed]), lost);
    await press("Stop, notify");
    expect(alerts()).toEqual(["It isn't known whether it stopped: couldn't reach the daemon"]);
  });

  it.each([
    ["stopped", programRow({ state: "stopped" })],
    [
      "confirmed again",
      { ...confirmed, confirmation: { ...CONFIRMATION, at: "2026-12-23T11:00:00.000Z" } },
    ],
  ])("drops what came of a stop once the program shows as %s", async (_, row) => {
    const { serve } = await open(programsBody([confirmed]), lost);
    await press("Stop, notify");
    serve(programsBody([{ ...confirmed, timeLimitSeconds: 11 }]));
    const unmoved = alerts().length;
    serve(programsBody([row]));
    expect([unmoved, alerts()]).toEqual([1, []]);
  });

  it("clears what the last try printed once the program is stopped", async () => {
    const ran = { exitCode: 0, problem: null, stdout: "one\n", stderr: "" };
    const answers = new Map([["/v1/programs/notify/try", ran]]);
    await open(programsBody([confirmed]), (path) => answers.get(path));
    await press("Try, notify");
    const shown = document.querySelector(".program-output")?.textContent;
    await press("Stop, notify");
    expect([
      shown,
      document.querySelector(".program-output"),
      document.querySelector('[role="status"]')?.textContent,
    ]).toEqual(["one\n", null, ""]);
  });

  it("offers a program whose confirmed text was altered to be confirmed or stopped, not tried", async () => {
    await open(programsBody([{ ...confirmed, altered: true }]));
    expect(buttons()).toEqual(["Read and confirm, notify", "Stop, notify"]);
  });

  it("lets a browser that may not act only read, and asks it to pair", async () => {
    const body = programsBody([programRow(), { ...confirmed, id: "find" }], [], { mayAct: false });
    await open(body);
    const before = buttons();
    act(() => document.querySelector<HTMLElement>(".program-pair button")?.click());
    expect([before, document.querySelector("form h3")?.textContent]).toEqual([
      ["Pair this browser", "Read, notify", "Read, find"],
      "Pair this browser",
    ]);
  });

  it("keeps a device's id folded under its line", async () => {
    await open(programsBody([], [changeRow()]));
    const line = document.querySelector("details");
    expect([line?.open, line?.querySelector("code")?.textContent]).toEqual([
      false,
      CONFIRMATION.deviceId,
    ]);
  });

  it("says why a try was refused", async () => {
    await open(programsBody([confirmed]), () => {
      throw refused("conflict", "notify is already running");
    });
    await press("Try, notify");
    expect(alerts()).toEqual(["notify is already running"]);
  });
});
