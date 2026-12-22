// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { CloseShell } from "./CloseShell.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

const press = (label: string) =>
  act(async () => {
    [...document.querySelectorAll("button")].find((b) => b.textContent === label)?.click();
  });

/** Close of a shell running `program`, what it confirmed, and a redraw with another program. */
function draw(program: string | null, answer: () => Promise<string | null>) {
  const closed: (string | null)[] = [];
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const onClose = (confirmed: string | null) => {
    closed.push(confirmed);
    return answer();
  };
  const show = (running: string | null) =>
    act(() => root.render(createElement(CloseShell, { label: "api", program: running, onClose })));
  show(program);
  return { closed, show };
}

const closes = () => Promise.resolve(null);
const alert = () => document.querySelector('[role="alert"]')?.textContent;

describe("CloseShell", () => {
  it("closes a shell at its prompt at once", async () => {
    const { closed } = draw(null, closes);
    await press("Close");
    expect(closed).toEqual([null]);
  });

  it("asks before it ends a program, naming it", async () => {
    const { closed } = draw("vim", closes);
    await press("Close…");
    expect([closed.length, document.querySelector('[role="alertdialog"] p')?.textContent]).toEqual([
      0,
      "vim is running in it, and ends with it.",
    ]);
  });

  it("confirms the program it asked about, though another runs by then", async () => {
    const { closed, show } = draw("vim", closes);
    await press("Close…");
    show("make");
    await press("Close shell");
    expect(closed).toEqual(["vim"]);
  });

  it("asks by the name of the program that kept it from closing", async () => {
    const { closed } = draw(null, () => Promise.resolve("make"));
    await press("Close");
    const said = alert();
    await press("Close…");
    await press("Close shell");
    expect([said, closed]).toEqual(["It wasn't closed: make is running in it.", [null, "make"]]);
  });

  it("gives focus to the close that asks, once the one pressed is refused", async () => {
    draw(null, () => Promise.resolve("make"));
    await press("Close");
    expect(document.activeElement?.textContent).toBe("Close…");
  });

  it("forgets that program once the page sees another run", async () => {
    const { closed, show } = draw(null, () => Promise.resolve("make"));
    await press("Close");
    show("vim");
    const said = alert();
    await press("Close…");
    await press("Close shell");
    expect([said, closed]).toEqual([undefined, [null, "vim"]]);
  });

  it("doesn't say it again when that other one ends", async () => {
    const { show } = draw(null, () => Promise.resolve("make"));
    await press("Close");
    show("vim");
    show(null);
    expect(alert()).toBeUndefined();
  });

  it("gives focus back to the close that failed", async () => {
    const answer = Promise.withResolvers<null>();
    draw("vim", () => answer.promise);
    await press("Close…");
    await press("Close shell");
    await act(async () => answer.reject(new Error("offline")));
    expect(document.activeElement?.textContent).toBe("Close…");
  });

  it("can be pressed again after a close that failed", async () => {
    const { closed } = draw(null, () => Promise.reject(new Error("offline")));
    await press("Close");
    await press("Close");
    expect(closed).toEqual([null, null]);
  });

  it("takes no second press while a close is on its way", async () => {
    const { closed } = draw(null, () => new Promise(() => undefined));
    await press("Close");
    await press("Close");
    expect(closed).toEqual([null]);
  });
});
