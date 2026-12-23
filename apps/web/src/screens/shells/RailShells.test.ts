// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { navigate } from "../../shell/router.tsx";
import { mounted } from "../needs-you/needs.fixture.ts";
import { keepLastRoom } from "../../terminal/last-room.ts";
import { StreamsContext } from "../../terminal/streams.ts";
import { fakeStreams } from "../../terminal/terminal.fixture.ts";
import { RailShells } from "./RailShells.tsx";
import { NOW, shellRead, shellsBody as body, wireId, wireShell as wire } from "./shells.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(() => {
  unmount();
  window.history.replaceState(null, "", "/");
});

function rail(answer?: (path: string) => unknown) {
  const page = mount(answer);
  const streams = fakeStreams({ screen: "" });
  page.render(
    createElement(StreamsContext, { value: streams }, createElement(RailShells, { now: NOW })),
  );
  const press = (label: string) =>
    act(async () => {
      [...page.element.querySelectorAll("button")].find((b) => b.textContent === label)?.click();
    });
  const names = () =>
    [...page.element.querySelectorAll(".shell-line-open")].map((e) => e.getAttribute("aria-label"));
  const posts = () => page.fake.sent.filter((s) => s.type === "act");
  return { ...page, streams, press, names, posts, sub: (n: number) => page.fake.opened(n).sub };
}

describe("RailShells", () => {
  it("lists the shells it can read, leaving out one it can't", () => {
    const { fake, sub, names } = rail();
    const odd = { ...wire(2), state: "shimmer" };
    act(() => fake.view(sub(1), body([wire(1, { label: "api" }), odd])));
    expect(names()).toEqual(["api, idle"]);
  });

  it("asks for more on Show more, keeping the list drawn meanwhile", async () => {
    const { fake, sub, names, press } = rail();
    act(() => fake.view(sub(1), body([wire(1)], 150)));
    await press("Show more");
    expect([fake.opened(2).args, names()]).toEqual([{ shown: 200 }, ["larkspur, idle"]]);
  });

  it("opens one shell however fast New shell is pressed, and goes to it", async () => {
    const opened = Promise.withResolvers<unknown>();
    const { fake, sub, press, posts } = rail(() => opened.promise);
    act(() => fake.view(sub(1), body([])));
    await press("New shell");
    await press("New shell");
    await act(async () => opened.resolve({ eventIds: [], terminalId: wireId("term", 9) }));
    expect([posts().map((s) => s.path), window.location.pathname]).toEqual([
      ["/v1/shells"],
      `/shells/${wireId("term", 9)}`,
    ]);
  });

  it("opens a shell at the room the page last gave a terminal, new or tried again", async () => {
    const opened = { eventIds: [], terminalId: wireId("term", 9) };
    const replies = [opened, opened, shellRead({ cwd: "/srv" }), opened, opened];
    const { fake, sub, press, posts, streams } = rail(() => replies.shift());
    act(() => fake.view(sub(1), body([wire(1, { state: "failed", cwd: "/srv" })])));
    await press("New shell");
    keepLastRoom(streams, { cols: 132, rows: 43 });
    await press("New shell");
    await press("Try again");
    const opens = posts().filter((s) => s.path === "/v1/shells");
    expect(opens.map((s) => s.body)).toEqual([
      {},
      { cols: 132, rows: 43 },
      { cwd: "/srv", theme: "dark", cols: 132, rows: 43 },
    ]);
  });

  it("tries a failed shell again in its own theme and whole folder, not its row's cut one", async () => {
    const whole = `/srv/${"deep/".repeat(60)}larkspur`;
    const opened = { eventIds: [], terminalId: wireId("term", 9) };
    const replies = [shellRead({ cwd: whole, theme: "light" }), opened, opened];
    const { fake, sub, press, posts } = rail(() => replies.shift());
    act(() => fake.view(sub(1), body([wire(1, { state: "failed", cwd: whole.slice(0, 200) })])));
    await press("Try again");
    expect(posts()[0]?.body).toEqual({ cwd: whole, theme: "light" });
  });

  it("says why no shell was opened, and lets it be asked again", async () => {
    const refusal = Object.assign(new Error("no"), {
      problem: { message: "All start slots are held." },
    });
    const { fake, sub, press, posts } = rail(() => Promise.reject(refusal));
    act(() => fake.view(sub(1), body([])));
    await press("New shell");
    const said = document.querySelector(".toast [role=alert]")?.textContent;
    await press("New shell");
    expect([said?.includes("All start slots are held."), posts().length]).toEqual([true, 2]);
  });

  it("leaves the person where they have gone while a new shell was opening", async () => {
    const reply = Promise.withResolvers<unknown>();
    const { fake, sub, press, posts } = rail(() => reply.promise);
    act(() => fake.view(sub(1), body([])));
    await press("New shell");
    act(() => navigate({ name: "tasks" }));
    await act(async () => reply.resolve({ eventIds: [], terminalId: wireId("term", 9) }));
    expect([posts().length, window.location.pathname]).toEqual([1, "/tasks"]);
  });
});
