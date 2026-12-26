// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { FrameContext } from "../../shell/frame.ts";
import { ProjectsProvider } from "../../shell/project.tsx";
import { rowsBody } from "../../shell/projects.fixture.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { presetsAnswer } from "../../subjects/presets.fixture.ts";
import { ShellPageDetails } from "./ShellPageDetails.tsx";
import { NOW, shellBody, shellsBody, wireId, wireShell } from "./shells.fixture.ts";
import { fleetBody } from "../fleet/fleet.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(() => {
  unmount();
  window.history.replaceState(null, "", "/");
});

const ID = wireId("term", 1);
const done = () => ({ eventIds: [], terminalId: ID });
const refused = (problem: object) => () =>
  Promise.reject(Object.assign(new Error("refused"), { problem }));

const drawn = () =>
  createElement(ProjectsProvider, null, createElement(ShellPageDetails, { id: ID, now: NOW }));

/** The Details of a shell the view gives as `over` makes it, its actions answered by `answer`. */
function details(over: Parameters<typeof shellBody>[1] = {}, answer: () => unknown = done) {
  const { fake, render } = mount((path) => (path === "/v1/presets" ? presetsAnswer([]) : answer()));
  render(drawn());
  act(() => fake.view(1, shellBody(1, over)));
  const posts = () => fake.sent.flatMap((s) => (s.type === "act" ? [[s.path, s.body]] : []));
  return { fake, posts };
}

const text = () => document.body.textContent;
const alerts = () => [...document.querySelectorAll("[role=alert]")].map((e) => e.textContent);
const press = (name: string) =>
  act(async () =>
    [...document.querySelectorAll("button")].find((b) => b.textContent === name)?.click(),
  );
/** Opens Rename, types `typed` and saves it. */
async function rename(typed: string) {
  await press("Rename");
  const field = document.querySelector("input");
  // Past React's own setter, which would keep it from seeing a change.
  const value = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value");
  act(() => {
    value?.set?.call(field, typed);
    field?.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await press("Save");
}

describe("ShellPageDetails", () => {
  it("links an agent's shell to its agent, and names what runs in it", () => {
    const agent = wireId("agent", 2);
    details({
      linkedAgentId: agent,
      foreground: { command: "vim", since: "2026-12-21T00:00:00Z" },
    });
    expect([document.querySelector("a")?.getAttribute("href"), text()]).toEqual([
      `/agents/${agent}`,
      expect.stringContaining("Runningvim"),
    ]);
  });

  it("calls the linked agent's link what the view calls that agent", () => {
    details({ linkedAgentId: wireId("agent", 2), linkedAgentLabel: "lark-lead" });
    expect(document.querySelector("a")?.textContent).toBe("lark-lead");
  });

  it("links an agent the view has no label for all the same", () => {
    details({ linkedAgentId: wireId("agent", 2), linkedAgentLabel: null });
    expect(document.querySelector("a")?.textContent).toBe("The agent it was opened beside");
  });

  it("asks again by the name of a program the daemon found running", async () => {
    const busy = [{ terminalId: ID, program: "vim" }];
    const { posts } = details({}, refused({ code: "busy", message: "vim is running", busy }));
    await press("Close");
    expect([posts(), alerts()]).toEqual([
      [[`/v1/shells/${ID}/close`, { generation: 3 }]],
      ["It wasn't closed: vim is running in it."],
    ]);
  });

  it("closes it once the program found is confirmed, naming that one alone", async () => {
    const busy = [{ terminalId: ID, program: "vim" }];
    const replies = [refused({ code: "busy", message: "vim is running", busy }), done];
    const { posts } = details({}, () => replies.shift()?.());
    await press("Close");
    await press("Close…");
    await press("Close shell");
    expect(posts()).toEqual([
      [`/v1/shells/${ID}/close`, { generation: 3 }],
      [`/v1/shells/${ID}/close`, { generation: 3, confirmedProgram: "vim" }],
    ]);
  });

  it("asks about no program the daemon found in another shell alone", async () => {
    const busy = [{ terminalId: wireId("term", 2), program: "make" }];
    details({}, refused({ code: "busy", message: "Something is running.", busy }));
    await press("Close");
    const offered = [...document.querySelectorAll("button")].map((b) => b.textContent);
    expect([offered.includes("Close…"), alerts().join()]).toEqual([
      false,
      expect.not.stringContaining("make"),
    ]);
  });

  it("says nothing failed when a close was taken but the shell's end isn't proven", async () => {
    const { posts } = details({}, refused({ code: "server_unconfirmed", message: "unproven" }));
    await press("Close");
    expect([posts().length, alerts()]).toEqual([1, []]);
  });

  it("says in a toast why a close didn't go through", async () => {
    details({}, refused({ code: "unavailable", message: "The daemon is stopping." }));
    await press("Close");
    expect(alerts().join()).toContain("The daemon is stopping.");
  });

  it("renames the shell, and says a refused name beside the field", async () => {
    const { posts } = details({}, refused({ code: "invalid_request", message: "Not that name." }));
    await rename("api");
    expect([posts(), document.querySelector("form [role=alert]")?.textContent]).toEqual([
      [[`/v1/shells/${ID}/rename`, { name: "api" }]],
      "Not that name.",
    ]);
  });

  it("says how to attach to it, unless it can't be", () => {
    const shown = ["bazhen terminals attach term_1", null].map((attachCommand) => {
      details({ attachCommand });
      const names = [...document.querySelectorAll("dt")].map((dt) => dt.textContent);
      const seen = [names.includes("Attach"), document.querySelector("dd code")?.textContent];
      unmount();
      return seen;
    });
    expect(shown).toEqual([
      [true, "bazhen terminals attach term_1"],
      [false, undefined],
    ]);
  });

  it("takes them on once the shell closes, where the page beside it isn't drawn", () => {
    window.history.replaceState(null, "", `/shells/${ID}`);
    const { fake } = details();
    act(() => fake.view(fake.subOf("shells"), shellsBody([wireShell(2)])));
    act(() => fake.view(fake.subOf("agents"), fleetBody([])));
    act(() => fake.view(fake.subOf("work.projects"), rowsBody([[1, "larkspur"]])));
    act(() => fake.gone(1, "not_found"));
    expect(window.location.pathname).toBe(`/shells/${wireId("term", 2)}`);
  });

  it("goes back to the page of a shell that has closed, once there is nowhere else to go", () => {
    window.history.replaceState(null, "", `/shells/${ID}`);
    const { fake, render } = mount(done);
    const leaveDetails = vi.fn<() => void>();
    const value = { dropDetails: () => () => {}, leaveDetails, showFleet: null };
    render(createElement(FrameContext, { value }, drawn()));
    act(() => fake.view(1, shellBody(1)));
    act(() => fake.view(fake.subOf("shells"), shellsBody([])));
    act(() => fake.view(fake.subOf("agents"), fleetBody([])));
    act(() => fake.view(fake.subOf("work.projects"), rowsBody([[1, "larkspur"]])));
    const before = leaveDetails.mock.calls.length;
    act(() => fake.gone(1, "not_found"));
    expect([before, leaveDetails.mock.calls.length, text()]).toEqual([0, 1, ""]);
  });
});
