// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ShellRow } from "../../subjects/agent.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { wireCard, wireId, wireShell } from "./agent.fixture.ts";
import { useAgentCommands } from "./commands.ts";

const { mount, unmount } = mounted();
afterEach(unmount);

const done = () => ({ agentId: wireId("agent", 1), eventIds: [] });
const refused = (code: string, message: string, more: object = {}) =>
  Promise.reject(Object.assign(new Error(message), { problem: { code, message, ...more } }));

/** `program` running in the agent's `n`th shell, as a refused close names it. */
const running = (n: number, program: string) => ({ terminalId: wireId("term", 10 + n), program });
const away = () => refused("unavailable", "The runtime is away.");
const NOTHING_CONFIRMED = { keepShells: [], confirmedBusy: [] };

const NO_SHELLS: ShellRow[] = [];

/** The commands of one agent, over a client that answers each in turn with the next of `replies`. */
function commanding(...replies: (() => unknown)[]) {
  const page = mount(() => (replies.shift() ?? done)());
  const seen: ReturnType<typeof useAgentCommands>[] = [];
  const launcherChanged = vi.fn<() => void>();
  const Probe = ({ card, shells }: { card: ReturnType<typeof wireCard>; shells: ShellRow[] }) => {
    seen.push(useAgentCommands(card, shells, launcherChanged));
    return null;
  };
  const show = (over: Parameters<typeof wireCard>[0] = {}, shells = NO_SHELLS) =>
    page.render(createElement(Probe, { card: wireCard(over), shells }));
  show();
  const last = () => {
    const commands = seen.at(-1);
    if (commands === undefined) throw new Error("nothing drawn");
    return commands;
  };
  const posts = () => page.fake.sent.filter((s) => s.type === "act");
  return { ...page, show, last, posts, launcherChanged };
}

const toasts = () =>
  [...document.querySelectorAll(".toast:not([data-exiting])")].map((e) => e.textContent ?? "");

const retry = () =>
  act(async () =>
    [...document.querySelectorAll("button")].find((b) => b.textContent === "Try again")?.click(),
  );

describe("useAgentCommands", () => {
  it("posts once for two presses, and stays pending until the agent has moved", async () => {
    const { show, last, posts } = commanding();
    await act(async () => {
      last().onRespawn(null);
      last().onRespawn(null);
    });
    const landed = last().pending;
    show({ generation: 4 });
    expect([posts().length, landed, last().pending]).toEqual([1, true, false]);
  });

  it("says a refusal of an agent with no name by its project", async () => {
    const { show, last } = commanding(away, away);
    show({ name: "" });
    await act(async () => last().onRespawn(null));
    await act(async () =>
      last()
        .onRename("docs")
        .catch(() => undefined),
    );
    const called = `lark (${wireId("agent", 1).slice(-6)})`;
    expect(
      ["Respawn", "Rename"].map((asked) =>
        toasts().some((said) => said.includes(`${asked} didn't go through for ${called}.`)),
      ),
    ).toEqual([true, true]);
  });

  it("says a refusal, and tries again under the same key", async () => {
    const { last, posts } = commanding(() => refused("unavailable", "The runtime is away."));
    await act(async () => last().onRespawn(null));
    const [said] = toasts();
    const between = last().pending;
    await retry();
    expect([
      said?.includes("Respawn didn't go through for agent @lark-3."),
      said?.includes("The runtime is away."),
      between,
      posts().map((post) => post.key),
      toasts(),
    ]).toEqual([true, true, false, ["key-1", "key-1"], []]);
  });

  it("says a start refused as its launcher changed, for it to be read again and not tried as it was", async () => {
    const why = "the launcher gateway runs `moved claude` now";
    const { last, launcherChanged } = commanding(() => refused("launcher_changed", why));
    await act(async () => last().onRespawn("d1"));
    const [said] = toasts();
    expect([
      launcherChanged.mock.calls.length,
      said?.includes(why),
      said?.includes("Try again"),
    ]).toEqual([1, true, false]);
  });

  it("has a restart refused as the agent went to work since asked, not said, until that is answered", async () => {
    const { last, posts } = commanding(() => refused("busy", "agent_1 is at work"));
    const seen: boolean[] = [last().restartRefused];
    await act(async () => last().onRestart("d1", false));
    seen.push(last().restartRefused);
    const said = toasts();
    await act(async () => {
      last().onRestart("d1", true);
      last().onRestartAnswered();
    });
    seen.push(last().restartRefused);
    expect([seen, said, posts().map(({ body }) => body)]).toEqual([
      [false, true, false],
      [],
      [
        { generation: 3, launcherDigest: "d1" },
        { generation: 3, launcherDigest: "d1", confirmBusy: true },
      ],
    ]);
  });

  it.each([
    ["put away", (on: ReturnType<typeof commanding>) => on.render(null)],
    ["started again", (on: ReturnType<typeof commanding>) => on.show({ generation: 4 })],
  ])("says that refusal in a toast, with no try again, once its panel is %s", async (_, leave) => {
    const reply = Promise.withResolvers<unknown>();
    const on = commanding(() => reply.promise);
    await act(async () => on.last().onRestart("d1", false));
    leave(on);
    await act(async () =>
      reply.reject(Object.assign(new Error("at work"), { problem: { code: "busy" } })),
    );
    expect([
      toasts().map((said) => [said.includes("Restart it again"), said.includes("Try again")]),
      on.last().restartRefused,
    ]).toEqual([[[true, false]], false]);
  });

  it("still says a refusal that comes once the panel is put away", async () => {
    const reply = Promise.withResolvers<unknown>();
    const { render, last } = commanding(() => reply.promise);
    await act(async () => last().onRespawn(null));
    render(null);
    await act(async () => reply.reject(new Error("away")));
    expect(toasts().length).toBe(1);
  });

  it("takes a close for unconfirmed only by its code, and only until the agent starts again", async () => {
    const { show, last } = commanding(
      () => refused("busy", "vim is running"),
      () => refused("server_unconfirmed", "it may still run"),
    );
    const close = () => act(async () => last().onClose(NOTHING_CONFIRMED));
    const seen: boolean[] = [];
    await close();
    seen.push(last().closeUnconfirmed);
    await close();
    seen.push(last().closeUnconfirmed);
    show({ generation: 4 });
    seen.push(last().closeUnconfirmed);
    expect(seen).toEqual([false, true, false]);
  });

  it("says a close that stands in the daemon's words, as no failure and with nothing to try", async () => {
    const stays = "it can't be reached. It stays closing.";
    const { last } = commanding(() =>
      refused("server_unconfirmed", stays, { closing: "Bazhen goes on." }),
    );
    await act(async () => last().onClose(NOTHING_CONFIRMED));
    const said = document.querySelector(".toast");
    expect([
      said?.textContent?.includes(`lark-3 is still closing. Bazhen goes on.`),
      said?.textContent?.includes("Try again"),
      document.querySelectorAll(".toast-failure").length,
      last().closeUnconfirmed,
      last().pending,
    ]).toEqual([true, false, 0, true, false]);
  });

  it("gathers what each refused close found running, with no try again, until the agent starts again", async () => {
    const busy = (...found: ReturnType<typeof running>[]) =>
      refused("busy", "close anyway", { busy: found });
    const { show, last } = commanding(
      () => busy(running(21, "vim")),
      () => busy(running(22, "cargo test")),
    );
    const close = () => act(async () => last().onClose(NOTHING_CONFIRMED));
    await close();
    const first = last().found;
    await close();
    const both = last().found;
    const said = toasts();
    show({ generation: 4 });
    expect([
      first,
      both,
      said.map((words) => [words.includes("cargo test"), words.includes("Try again")]),
      last().found,
    ]).toEqual([
      [running(21, "vim")],
      [running(21, "vim"), running(22, "cargo test")],
      [[true, false]],
      [],
    ]);
  });

  it("forgets what a refused close found in a shell once its row changes", async () => {
    const { show, last } = commanding(() =>
      refused("busy", "close anyway", { busy: [running(1, "vim")] }),
    );
    show({}, [wireShell(1, null)]);
    await act(async () => last().onClose(NOTHING_CONFIRMED));
    const before = last().found;
    show({}, [wireShell(1, "less")]);
    expect([before, last().found]).toEqual([[running(1, "vim")], []]);
  });

  it("gives back why a name is taken, and says any other failure in a toast", async () => {
    const { last } = commanding(
      () => refused("conflict", "wren is taken"),
      () => refused("unavailable", "Away."),
    );
    const outcomes: unknown[] = [];
    await act(async () => outcomes.push(await last().onRename("wren")));
    outcomes.push(toasts().length);
    await act(async () => {
      await last()
        .onRename("wren")
        .catch(() => outcomes.push("rejected"));
    });
    outcomes.push(toasts().map((said) => said.includes("for agent @lark-3.")));
    expect(outcomes).toEqual(["wren is taken", 0, "rejected", [true]]);
  });
});
