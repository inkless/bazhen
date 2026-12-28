// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { TICKET_AGAIN_MS, useFileLink } from "./file-link.ts";
import { fakeSubjects } from "./subjects.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

beforeEach(() => {
  vi.useFakeTimers();
});
afterEach(() => {
  vi.useRealTimers();
});

/** The links drawn to a file, with what was asked for them and how to draw one to another file. */
async function linked(elsewhere: boolean) {
  const fake = fakeSubjects();
  const links: string[] = [];
  function Link({ address }: { address: string }) {
    links.push(useFileLink(address, elsewhere));
    return null;
  }
  const root = createRoot(document.createElement("div"));
  const draw = (address: string) =>
    act(async () => {
      root.render(createElement(fake.Provide, null, createElement(Link, { address })));
      await Promise.resolve();
    });
  await draw("a.html");
  const tickets = () => fake.sent.filter(({ type }) => type === "ticket").length;
  return { links, draw, tickets, leave: () => act(() => root.unmount()) };
}

it("carries a ticket for another browser, asked again while the link is shown", async () => {
  const { links, tickets, leave } = await linked(true);
  expect(links.at(-1)).toBe("/v1/files/a.html?ticket=a-ticket");
  await act(() => vi.advanceTimersByTimeAsync(TICKET_AGAIN_MS));
  expect(tickets()).toBe(2);
  leave();
  await vi.advanceTimersByTimeAsync(TICKET_AGAIN_MS);
  expect(tickets()).toBe(2);
});

it("never shows one file's ticket on another's link", async () => {
  const { links, draw } = await linked(true);
  const before = links.length;
  await draw("b.html");
  expect(links[before]).toBe("/v1/files/b.html");
  expect(links.at(-1)).toBe("/v1/files/b.html?ticket=a-ticket");
});

it("is the plain address where this page shows no pass", async () => {
  const { links } = await linked(false);
  expect(new Set(links)).toEqual(new Set(["/v1/files/a.html"]));
});
