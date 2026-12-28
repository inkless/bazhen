// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { ProjectsProvider } from "../../shell/project.tsx";
import { navigate } from "../../shell/router.tsx";
import { mounted } from "../needs-you/needs.fixture.ts";
import { type OfferedShell, useOffers } from "./offers.ts";
import { RailShells } from "./RailShells.tsx";
import { ShellPage } from "./ShellPage.tsx";
import {
  NOW,
  shellBody,
  shellRead,
  shellRow,
  shellsBody,
  wireId,
  wireShell,
} from "./shells.fixture.ts";
import type { ShellOffer } from "./standing.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(() => {
  unmount();
  window.history.replaceState(null, "", "/");
});

const NEW = `term_${"0".repeat(12)}7${"0".repeat(3)}8${"9".repeat(15)}`;
const done = () => ({ eventIds: [], terminalId: NEW });
const refused = (code: string, message: string) =>
  Promise.reject(Object.assign(new Error(message), { problem: { code, message } }));

/** Answers each action in turn with the next of `replies`. */
const answers =
  (...replies: unknown[]) =>
  () =>
    replies.shift();

const shell = (state: OfferedShell["state"]): OfferedShell => ({
  ...shellRow("s1", { state, cwd: "/srv" }),
  generation: 3,
});

/** The offers of one shell, over a client that answers as `answer` says. */
function offering(
  row: OfferedShell,
  answer: (path: string) => unknown = done,
  onReplaced?: (id: string) => void,
) {
  const page = mount(answer);
  const seen: ReturnType<typeof useOffers>[] = [];
  const Probe = ({ rows }: { rows: readonly OfferedShell[] }) => {
    seen.push(useOffers(rows, onReplaced && (() => onReplaced)));
    return null;
  };
  const show = (rows: readonly OfferedShell[]) => page.render(createElement(Probe, { rows }));
  show([row]);
  const press = (offer: ShellOffer) => act(async () => seen.at(-1)?.onOffer("s1", offer));
  const posts = () =>
    page.fake.sent.flatMap((s) => (s.type === "act" ? [[s.path, s.body, s.key]] : []));
  /** Each read and action, in the order sent. */
  const sent = () =>
    page.fake.sent.flatMap((s) =>
      s.type === "get" || s.type === "act" ? [`${s.type} ${s.path}`] : [],
    );
  return {
    show,
    press,
    posts,
    sent,
    pending: () => seen.at(-1)?.pending.has("s1"),
    last: () => seen.at(-1),
  };
}

/** What the toasts still open say. */
const toasts = () =>
  [...document.querySelectorAll(".toast:not([data-exiting])")].map((e) => e.textContent);

const retry = () =>
  act(async () => {
    [...document.querySelectorAll<HTMLButtonElement>(".toast:not([data-exiting]) button")]
      .find((b) => b.textContent === "Try again")
      ?.click();
  });

/** Presses Try again in the part of the screen `where` names. */
const tryIn = (where: string) =>
  act(async () =>
    [...document.querySelectorAll<HTMLButtonElement>(`${where} button`)]
      .find((b) => b.textContent === "Try again")
      ?.click(),
  );

/** The path of each request sent; nothing for what has none. */
const pathsOf = (sent: readonly object[]) => sent.map((one) => Reflect.get(one, "path"));

describe("useOffers", () => {
  it("dismisses by force only a shell that is closing", async () => {
    const sent = [];
    for (const state of ["closing", "failed", "lost"] as const) {
      const { press, posts } = offering(shell(state));
      await press("dismiss");
      sent.push(posts()[0]?.[1]);
    }
    expect(sent).toEqual([{ generation: 3, force: true }, { generation: 3 }, { generation: 3 }]);
  });

  it("goes to the shell a restart puts in its place, typing its last line if asked", async () => {
    const { press, posts } = offering(shell("lost"));
    await press("restart-and-type");
    expect([posts()[0]?.slice(0, 2), window.location.pathname]).toEqual([
      ["/v1/shells/s1/restart", { generation: 3, retype: true }],
      `/shells/${NEW}`,
    ]);
  });

  it("leaves the person where they have gone while a restart was on its way", async () => {
    const reply = Promise.withResolvers<unknown>();
    const { press, posts } = offering(shell("lost"), () => reply.promise);
    await press("restart");
    act(() => navigate({ name: "tasks" }));
    await act(async () => reply.resolve(done()));
    expect([posts().length, window.location.pathname]).toEqual([1, "/tasks"]);
  });

  it("dismisses a failed shell only once another is open in its folder", async () => {
    const opened = Promise.withResolvers<unknown>();
    const read = shellRead({ cwd: "/srv" });
    const { press, posts } = offering(shell("failed"), answers(read, opened.promise, done()));
    await press("try-again");
    const before = posts().map(([path, body]) => [path, body]);
    await act(async () => opened.resolve(done()));
    expect([before, posts().map(([path]) => path)]).toEqual([
      [["/v1/shells", { cwd: "/srv" }]],
      ["/v1/shells", "/v1/shells/s1/close"],
    ]);
  });

  it("opens in the folder the daemon holds, and dismisses the generation the person saw", async () => {
    const read = shellRead({ cwd: "/srv/whole" });
    const { press, posts } = offering(shell("failed"), answers(read, done(), done()));
    await press("try-again");
    expect(posts().map(([path, body]) => [path, body])).toEqual([
      ["/v1/shells", { cwd: "/srv/whole" }],
      ["/v1/shells/s1/close", { generation: 3 }],
    ]);
  });

  it("tries a shell opened beside an agent again beside it", async () => {
    const linkedAgentId = wireId("agent", 1);
    const read = shellRead({ linkedAgentId });
    const { press, posts } = offering(shell("failed"), answers(read, done(), done()));
    await press("try-again");
    expect(posts()[0]?.slice(0, 2)).toEqual(["/v1/shells", { linkedAgentId }]);
  });

  it.each([
    ["restart", "lost", [done()]],
    ["try-again", "failed", [shellRead(), done(), done()]],
  ] as const)(
    "hands on the shell %s opens, and stays where it is",
    async (offer, state, replies) => {
      const replaced: string[] = [];
      const { press } = offering(shell(state), answers(...replies), (id) => replaced.push(id));
      await press(offer);
      expect([replaced, window.location.pathname]).toEqual([[NEW], "/"]);
    },
  );

  it("is pending from Try again until the shell opens, and takes no second press", async () => {
    const read = Promise.withResolvers<unknown>();
    const opened = Promise.withResolvers<unknown>();
    const replies = answers(read.promise, opened.promise, done());
    const { press, sent, pending } = offering(shell("failed"), replies);
    await press("try-again");
    await press("try-again");
    const reading = [pending(), sent().length];
    await act(async () => read.resolve(shellRead()));
    await press("try-again");
    expect([reading, pending(), sent()]).toEqual([
      [true, 1],
      true,
      ["get /v1/views/shell?id=s1", "act /v1/shells"],
    ]);
  });

  it.each([
    ["is refused", () => refused("not_found", "The shell is gone.")],
    ["holds no shell", () => ({ at: 1, body: { fields: {}, lists: { shell: [] } } })],
  ])("opens nothing when the folder's read %s, and tries under the same key", async (_, failed) => {
    const replies = [failed, () => shellRead(), done, done];
    const { press, posts } = offering(shell("failed"), () => replies.shift()?.());
    await press("try-again");
    const before = [posts().length, toasts()];
    await retry();
    expect([before, posts()[0]?.[2]]).toEqual([
      [0, [expect.stringContaining("Try again didn't go through for larkspur.")]],
      "key-1",
    ]);
  });

  it.each([
    ["a newer generation", { generation: 4 }],
    ["it running", { state: "running", started: true }],
  ] as const)("opens and dismisses nothing when the read shows %s", async (_, now) => {
    const { show, press, posts, pending } = offering(shell("failed"), answers(shellRead(now)));
    await press("try-again");
    const before = [posts(), toasts(), pending()];
    show([shell("running")]);
    expect([before, pending()]).toEqual([
      [[], [expect.stringContaining("larkspur was already restarted or changed")], true],
      false,
    ]);
  });

  it("takes one Try again between the shell's page and the rail", async () => {
    const read = Promise.withResolvers<unknown>();
    const { fake, render } = mount(() => read.promise);
    render(
      createElement(
        ProjectsProvider,
        null,
        createElement(RailShells, { now: NOW }),
        createElement(ShellPage, { id: wireId("term", 1), now: NOW }),
      ),
    );
    const failed = { state: "failed", started: false } as const;
    act(() => fake.view(fake.subOf("shells"), shellsBody([wireShell(1, failed)])));
    act(() => fake.view(fake.subOf("shell"), shellBody(1, failed)));
    await tryIn(".shell-notice-offers");
    await tryIn(".shell-line-notice");
    const once = `/v1/views/shell?id=${wireId("term", 1)}`;
    expect(pathsOf(fake.sent).filter((path) => path === once)).toHaveLength(1);
  });

  it("posts once for two presses, and stays pending until the row changes", async () => {
    const { show, press, posts, pending, last } = offering(shell("lost"));
    await press("dismiss");
    const landed = pending();
    show([shell("closing")]);
    await act(async () => {
      last()?.onOffer("s1", "dismiss");
      last()?.onOffer("s1", "dismiss");
    });
    expect([landed, pending(), posts().length]).toEqual([true, true, 2]);
  });

  it("says a refusal, and tries again under the same key", async () => {
    const { press, posts } = offering(
      shell("lost"),
      answers(refused("unavailable", "The runtime is away."), done()),
    );
    await press("dismiss");
    const [said] = toasts();
    await retry();
    const keys = posts().map((post) => post[2]);
    expect([
      said?.includes("Dismiss didn't go through for larkspur."),
      said?.includes("The runtime is away."),
      keys.length,
      new Set(keys).size,
      toasts(),
    ]).toEqual([true, true, 2, 1, []]);
  });

  it("closes a refusal's toast once its shell has gone", async () => {
    const { show, press } = offering(shell("lost"), () => refused("unavailable", "Away."));
    await press("dismiss");
    const before = toasts().length;
    show([]);
    expect([before, toasts().length]).toEqual([1, 0]);
  });

  it("says no refusal of a force close that nothing yet proves ended the shell", async () => {
    const { press, last } = offering(shell("creating"), () =>
      refused("server_unconfirmed", "it may have started"),
    );
    await press("force-close");
    expect([toasts(), last()?.closedAt.has("s1")]).toEqual([[], true]);
  });

  it("says a close that stands is still closing, with nothing to try, and keeps when it was sent", async () => {
    const stays = "it can't be reached. It stays closing.";
    const { press, last } = offering(shell("creating"), () =>
      Promise.reject(
        Object.assign(new Error(stays), {
          problem: { code: "unavailable", message: stays, closing: "Bazhen goes on." },
        }),
      ),
    );
    await press("force-close");
    expect([
      toasts().map((said) => [
        said.includes(`larkspur is still closing. Bazhen goes on.`),
        said.includes("Try again"),
      ]),
      last()?.closedAt.has("s1"),
    ]).toEqual([[[true, false]], true]);
  });

  it("forgets when it closed a shell once the close is refused", async () => {
    const reply = Promise.withResolvers<unknown>();
    const { press, last } = offering(shell("creating"), () => reply.promise);
    await press("force-close");
    const sent = last()?.closedAt.has("s1");
    await act(async () => reply.reject(new Error("away")));
    expect([sent, last()?.closedAt.has("s1")]).toEqual([true, false]);
  });
});
