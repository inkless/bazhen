// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { mounted } from "../needs-you/needs.fixture.ts";
import { type OfferedShell, useOffers } from "./offers.ts";
import { shellRow } from "./shells.fixture.ts";
import type { ListOffer } from "./standing.ts";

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
function offering(row: OfferedShell, answer: (path: string) => unknown = done) {
  const page = mount(answer);
  const seen: ReturnType<typeof useOffers>[] = [];
  const Probe = ({ rows }: { rows: readonly OfferedShell[] }) => {
    seen.push(useOffers(rows));
    return null;
  };
  const show = (rows: readonly OfferedShell[]) => page.render(createElement(Probe, { rows }));
  show([row]);
  const press = (offer: ListOffer) => act(async () => seen.at(-1)?.onOffer("s1", offer));
  const posts = () =>
    page.fake.sent.flatMap((s) => (s.type === "act" ? [[s.path, s.body, s.key]] : []));
  return {
    show,
    press,
    posts,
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

  it("forgets when it closed a shell once the close is refused", async () => {
    const reply = Promise.withResolvers<unknown>();
    const { press, last } = offering(shell("creating"), () => reply.promise);
    await press("force-close");
    const sent = last()?.closedAt.has("s1");
    await act(async () => reply.reject(new Error("away")));
    expect([sent, last()?.closedAt.has("s1")]).toEqual([true, false]);
  });
});
