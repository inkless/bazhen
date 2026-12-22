// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { AppKeysProvider } from "../../shell/keys/AppKeys.tsx";
import { type ShellRow, useAgent } from "../../subjects/agent.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { AgentRoom, type AgentRoomProps } from "./AgentRoom.tsx";
import { NOW, agentBody, wireCard, wireId, wireShell } from "./agent.fixture.ts";
import { UNSERVED } from "./dock.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(() => {
  unmount();
  window.history.replaceState(null, "", "/");
});

const AGENT = wireId("agent", 1);
const CARD = wireCard({ state: "starting", terminalId: null });
const LIGHT = { ...CARD, theme: "light" as const };
/** The shell every open and restart answers. */
const NEW = 9;
const opened = () => ({ eventIds: [], terminalId: wireId("term", 10 + NEW) });

/** The theme a shell was asked for in. */
const themeOf = ({ body }: { body?: unknown }): unknown => Reflect.get(Object(body), "theme");

/** A shell named "shell n", with no terminal to draw. */
const shell = (n: number, over: Partial<ShellRow> = {}) =>
  wireShell(n, null, { ...UNSERVED, ...over });

/** The room of the agent as its view tells of it, once it does. */
function Live({ size }: Pick<AgentRoomProps, "size">) {
  const live = useAgent(AGENT);
  const card = live.status === "ready" ? live.data.card : null;
  if (live.status !== "ready" || card === null) return null;
  return createElement(AgentRoom, { agent: { ...live.data, card }, size, now: NOW });
}

/** The room with `shells`, of `count` in all, over a client that answers as `answer` says. */
function room(
  shells: ShellRow[],
  {
    size = "large",
    answer = opened,
    count,
  }: { size?: AgentRoomProps["size"]; answer?: () => unknown; count?: number } = {},
) {
  const page = mount(answer);
  const list = (rows: ShellRow[], all = rows.length, card = CARD) =>
    act(() => page.fake.view(1, agentBody({ card, shells: rows, fields: { shellCount: all } })));
  page.render(createElement(AppKeysProvider, null, createElement(Live, { size })));
  list(shells, count);
  const posts = () => page.fake.sent.flatMap((s) => (s.type === "act" ? [s] : []));
  return { list, posts };
}

const press = (name: string) =>
  act(async () => {
    const all = [...document.querySelectorAll("button")];
    const button = all.find((b) => b.textContent === name);
    if (button === undefined) throw new Error(`No button "${name}"`);
    button.focus();
    button.click();
  });

const tabs = () => [...document.querySelectorAll<HTMLElement>("[role=tab]")];
const picked = () =>
  tabs()
    .find((tab) => tab.getAttribute("aria-selected") === "true")
    ?.querySelector(".tab-label")?.textContent;
const pick = (n: number) => act(async () => tabs()[n]?.click());

/** Presses Mod with the key at `code`, as sent where Mod is Ctrl with Shift. */
const chord = (code: string) =>
  act(async () => {
    const init = { code, key: code, ctrlKey: true, shiftKey: true };
    window.dispatchEvent(
      new KeyboardEvent("keydown", { ...init, bubbles: true, cancelable: true }),
    );
  });

/** Puts what stands for a drawn terminal's input in `region`, as none is drawn here. */
const terminalIn = (region: string) => {
  const host = document.createElement("div");
  host.className = "terminal-host";
  const input = document.createElement("textarea");
  input.className = "xterm-helper-textarea";
  host.append(input);
  document.querySelector(region)?.append(host);
  return input;
};

const hasDock = () => document.querySelector(".dock") !== null;
const layout = () => {
  const panes = document.querySelector<HTMLElement>(".docked-room-panes");
  return [panes?.dataset["position"], panes?.dataset["expanded"]];
};

describe("AgentRoom", () => {
  it("opens one shell however often it is asked, in the agent's theme", async () => {
    const { promise, resolve } = Promise.withResolvers<unknown>();
    const { posts } = room([], { answer: () => promise });
    await press("+ Shell here");
    await chord("Backslash");
    const sent = posts().map(({ path, body }) => [path, body]);
    await act(async () => resolve(opened()));
    expect(sent).toEqual([["/v1/shells", { linkedAgentId: AGENT, theme: "dark" }]]);
  });

  it("shows a new shell once it is listed, and the one before until then and after it", async () => {
    const { list } = room([shell(1), shell(2)]);
    await pick(1);
    await press("+ Shell here");
    const seen = [picked()];
    list([shell(1), shell(2), shell(NEW)]);
    seen.push(picked());
    list([shell(1), shell(2)]);
    seen.push(picked());
    expect(seen).toEqual(["shell 2", "shell 9", "shell 2"]);
  });

  it("goes to the page of a new shell past the most that are listed", async () => {
    const { list } = room([shell(1)]);
    await press("+ Shell here");
    const before = window.location.pathname;
    list([shell(1)], 2);
    expect([before, window.location.pathname]).toEqual(["/", `/shells/${wireId("term", 19)}`]);
  });

  it("asks again just as it did for a shell whose answer was lost, and afresh next", async () => {
    const replies = [() => Promise.reject(new Error("away")), opened, opened];
    const { list, posts } = room([], { answer: () => replies.shift()?.() });
    await press("+ Shell here");
    list([], 0, LIGHT);
    await press("+ Shell here");
    await press("+ Shell here");
    const keys = posts().map(({ key }) => key);
    expect([posts().map(themeOf), keys[0] === keys[1], keys[1] === keys[2]]).toEqual([
      ["dark", "dark", "light"],
      true,
      false,
    ]);
  });

  it("asks afresh, in the agent's theme by then, for a shell the daemon refused", async () => {
    const problem = { code: "terminal_limit", message: "too many are open" };
    const refuse = () => Promise.reject(Object.assign(new Error("full"), { problem }));
    const replies = [refuse, opened];
    const { list, posts } = room([], { answer: () => replies.shift()?.() });
    await press("+ Shell here");
    list([], 0, LIGHT);
    await press("+ Shell here");
    const [first, second] = posts().map(({ key }) => key);
    expect([posts().map(themeOf), first === second]).toEqual([["dark", "light"], false]);
  });

  it("shows the shell a lost one was restarted as", async () => {
    const { list } = room([shell(1), shell(2, { state: "lost", needsRestart: null })]);
    await pick(1);
    await press("Restart");
    list([shell(1), shell(NEW)]);
    expect(picked()).toBe("shell 9");
  });

  it("counts the shells it doesn't list, in the dock and on the button", () => {
    room([shell(1)], { count: 4 });
    expect([
      document.querySelector(".dock-unlisted")?.textContent,
      document.querySelector(".shells-button")?.textContent,
    ]).toEqual(["3 more not shown", "Shells 4"]);
  });

  it("asks of the program a refused close found running", async () => {
    const id = wireId("term", 11);
    const problem = {
      code: "busy",
      message: "vim is running",
      busy: [{ terminalId: id, program: "vim" }],
    };
    const { posts } = room([shell(1)], {
      answer: () => Promise.reject(Object.assign(new Error("busy"), { problem })),
    });
    await press("Close shell 1");
    const question = document.querySelector("[role=alertdialog]")?.getAttribute("aria-label");
    expect([question, posts().map(({ path }) => path)]).toEqual([
      "vim is still running in shell 1. Closing the shell stops it.",
      [`/v1/shells/${id}/close`],
    ]);
  });

  it("keeps the dock hidden in a medium window until it is asked for", async () => {
    room([shell(1)], { size: "medium" });
    const before = hasDock();
    await press("Shells 1");
    expect([before, hasDock()]).toEqual([false, true]);
  });

  it("moves focus to the button that shows the dock again as Hide goes with it", async () => {
    room([shell(1)]);
    await press("Hide");
    expect([hasDock(), document.activeElement?.textContent]).toEqual([false, "Shells 1"]);
  });

  it("sets the dock beside the terminal, and gives it more room, as asked", async () => {
    room([shell(1)]);
    const before = layout();
    await press("Move right");
    await press("Expand");
    expect([before, layout()]).toEqual([
      ["bottom", "false"],
      ["right", "true"],
    ]);
  });
});

describe("AgentRoom's keys", () => {
  it("steps through the shells, round from the last to the first and back", async () => {
    room([shell(1), shell(2)]);
    const seen = [];
    for (const code of ["BracketRight", "BracketRight", "BracketLeft"]) {
      await chord(code);
      seen.push(picked());
    }
    expect(seen).toEqual(["shell 2", "shell 1", "shell 2"]);
  });

  it("steps through the agent too in a compact window, where it is a tab", async () => {
    room([shell(1)], { size: "compact" });
    const seen = [picked()];
    await chord("BracketRight");
    seen.push(picked());
    await chord("BracketRight");
    seen.push(picked());
    expect(seen).toEqual(["lark-3", "shell 1", "lark-3"]);
  });

  it("goes back to the agent's terminal as its key hides the dock from a shell's", async () => {
    room([shell(1)]);
    const agents = terminalIn(".docked-room-main");
    terminalIn(".dock").focus();
    await chord("KeyJ");
    expect([hasDock(), document.activeElement === agents]).toEqual([false, true]);
  });

  it("hides and shows the dock, and shows it for a new shell", async () => {
    room([shell(1)]);
    const seen = [];
    for (const code of ["KeyJ", "KeyJ", "KeyJ", "Backslash"]) {
      await chord(code);
      seen.push(hasDock());
    }
    expect(seen).toEqual([false, true, false, true]);
  });
});
