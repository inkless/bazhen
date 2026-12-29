// @vitest-environment happy-dom
import type { DesktopAnswer, DesktopComputer } from "../../host/desktop-bridge.ts";
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { desktopComputer, desktopComputers, fakeBridge } from "../../host/app-computers.fixture.ts";
import { appComputers } from "../../host/app-computers.ts";
import { fakeHost } from "../../host/host.fixture.ts";
import { HostContext } from "../../host/hooks.ts";
import type { Host } from "../../host/host.ts";
import { computersBody } from "../../subjects/computers.fixture.ts";
import { fakeSubjects } from "../../subjects/subjects.fixture.ts";
import { OtherComputers } from "./OtherComputers.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

/** The section over a daemon that says `fields` of its computer and has each act answered by `answer`. */
function draw(
  computers: Host["computers"],
  fields: Parameters<typeof computersBody>[2] = {},
  answer?: () => unknown,
) {
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const host = { ...fakeHost().host, computers };
  const fake = fakeSubjects(answer, () => ({ body: computersBody([], [], fields) }));
  const section = createElement(fake.Provide, null, createElement(OtherComputers));
  act(() => root.render(createElement(HostContext, { value: host }, section)));
  return fake;
}
const BOX = desktopComputer("box", { name: "dev box", destination: "me@my-box" });
const MAC = desktopComputer("mac", { name: "Mac", destination: "my-mac" });

/** The section in an app that shows `others`, and what it asks of the app, answered by `answer`. */
function open(...asked: Parameters<typeof appOf>) {
  const app = appOf(...asked);
  draw(appComputers(app.bridge));
  return app;
}
const appOf = (
  others: readonly DesktopComputer[],
  answer?: (asked: readonly unknown[]) => DesktopAnswer | Promise<DesktopAnswer>,
) => fakeBridge(desktopComputers(...others), answer);

/** `answer`, which the test has. */
const given = (answer: DesktopAnswer | undefined): DesktopAnswer => {
  if (answer === undefined) throw new Error("the test has no more answers");
  return answer;
};

const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 0)));
const leaveSettings = () => act(async () => roots.pop()?.unmount());

const nameOf = (one: Element) => one.getAttribute("aria-label") ?? one.textContent;
const names = () =>
  [...document.querySelectorAll(".project-order-name")].map((one) => one.textContent);
const says = () =>
  [...document.querySelectorAll(".project-order-folder")].map((one) => one.textContent);
const buttons = () => [...document.querySelectorAll("button")];
const press = (name: string) =>
  act(async () => {
    const button = buttons().find((one) => nameOf(one) === name);
    button?.focus();
    button?.click();
  });
const focused = () => document.activeElement && nameOf(document.activeElement);
const title = () => document.querySelector("[role=dialog] h2")?.textContent;
const field = (label: string) =>
  [...document.querySelectorAll("label")]
    .find((one) => one.querySelector("span")?.textContent === label)
    ?.querySelector("input") ?? undefined;
const type = (label: string, text: string) =>
  act(async () => {
    const input = field(label);
    // Through the prototype, past React's own tracking of the value, as typing sets it.
    Reflect.set(HTMLInputElement.prototype, "value", text, input);
    input?.dispatchEvent(new Event("input", { bubbles: true }));
  });
const submit = () =>
  act(async () => {
    document
      .querySelector("form")
      ?.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
  });
const alert = () => document.querySelector("[role=alert]")?.textContent;
const SSH = "What you type after ssh";

describe("the other computers in Settings", () => {
  it("lists this computer first, then each with what is typed after ssh, and who is away", () => {
    open([BOX, { ...MAC, isAway: true }]);
    expect([names(), says()]).toEqual([
      ["PC", "dev box", "Mac"],
      ["This computer", "ssh me@my-box", "Can't be reached nowssh my-mac"],
    ]);
  });

  it("has one to edit for each but this one, and nothing to order where there is one", () => {
    open([BOX]);
    expect(buttons().map(nameOf)).toEqual(["Add a computer", "Edit dev box"]);
  });

  it("tells an older app to be updated, and has this computer there still", async () => {
    draw("older");
    await settle();
    expect([document.querySelector("section p")?.textContent, names()]).toEqual([
      "This app is older than Bazhen here. Update it, then open it again, to add and manage computers.",
      ["PC"],
    ]);
  });

  it("moves one among the others, never before this one, with the focus on its button", async () => {
    const { asked } = open([BOX, MAC]);
    await press("Reorder");
    const off = buttons()
      .filter((one) => one.disabled)
      .map(nameOf);
    await press("Move Mac up");
    expect([off, asked, names(), focused()]).toEqual([
      ["Move dev box up", "Move Mac down"],
      [["move", "mac", 0]],
      ["PC", "Mac", "dev box"],
      // It can go no further up, so the way back has the focus.
      "Move Mac down",
    ]);
    expect(document.querySelector("[role=status]")?.textContent).toBe("Mac: place 2 of 3.");
  });
});

/** What the page had the daemon do, and whether it asked its health after. */
const saved = ({ sent }: ReturnType<typeof draw>) =>
  sent.flatMap<unknown>((one) => {
    if (one.type === "health") return ["health"];
    return one.type === "act" ? [[one.path, one.body]] : [];
  });

describe("this computer's name", () => {
  it("is given in a browser too, where it has the list to itself", async () => {
    const fake = draw(null, { name: null, host: "pc.local" });
    await settle();
    expect([names(), says(), buttons().map(nameOf)]).toEqual([
      ["pc.local"],
      ["This computer"],
      ["Edit pc.local"],
    ]);
    await press("Edit pc.local");
    expect([title(), field("Name")?.value]).toEqual(["Edit this computer", ""]);
    await type("Name", " Desk ");
    await submit();
    expect([saved(fake), title()]).toEqual([
      [["/v1/computer/name", { name: "Desk" }], "health"],
      undefined,
    ]);
  });

  it("is its host's again once it is emptied", async () => {
    const fake = draw(appComputers(appOf([BOX]).bridge), { name: "Desk" });
    await settle();
    expect(names()).toEqual(["Desk", "dev box"]);
    await press("Edit Desk");
    expect(field("Name")?.value).toBe("Desk");
    await type("Name", "");
    await submit();
    expect(saved(fake)).toEqual([["/v1/computer/name", { name: null }], "health"]);
  });

  it("has a window that is never taken for the one of another computer", async () => {
    const complains = vi.spyOn(console, "error").mockImplementation(() => undefined);
    draw(appComputers(appOf([BOX]).bridge));
    await settle();
    await press("Edit PC");
    const first = title();
    await press("Cancel");
    await press("Edit dev box");
    const said = complains.mock.calls;
    complains.mockRestore();
    expect([first, title(), said]).toEqual(["Edit this computer", "Edit dev box", []]);
  });

  it("stays in its field with why it wasn't taken", async () => {
    const problem = { code: "bad_request", message: "It can't be shown.", retryable: false };
    const fake = draw(null, {}, () =>
      Promise.reject(Object.assign(new Error(problem.message), { problem })),
    );
    await settle();
    await press("Edit PC");
    await type("Name", "Desk");
    await submit();
    await settle();
    expect([alert(), field("Name")?.value, saved(fake).length]).toEqual([
      "Nothing was changed: It can't be shown.",
      "Desk",
      1,
    ]);
  });

  it("can only be looked at from a device that isn't paired", async () => {
    draw(null, { mayAct: false });
    await settle();
    expect([names(), buttons()]).toEqual([["PC"], []]);
  });
});

describe("adding a computer", () => {
  it("asks the app, and closes once it is there", async () => {
    const { asked } = open([]);
    await press("Add a computer");
    expect(title()).toBe("Add a computer");
    await type(SSH, " my-box ");
    await submit();
    expect([asked, title()]).toEqual([[["add", "my-box", null]], undefined]);
  });

  it("says why not in the app's words, and goes with the next key", async () => {
    open([], () => ({ kind: "refused", why: "ssh: no such host" }));
    await press("Add a computer");
    await type(SSH, "gone");
    await submit();
    expect([alert(), document.activeElement === field(SSH)]).toEqual(["ssh: no such host", true]);
    await type(SSH, "gon");
    expect([alert(), title()]).toEqual([undefined, "Add a computer"]);
  });

  it("asks for a name where the computer has none, and for its address again once refused", async () => {
    const answers: DesktopAnswer[] = [
      { kind: "unnamed", name: "my-box" },
      { kind: "refused", why: "ssh: gone" },
    ];
    const { asked } = open([], () => Promise.resolve(answers.shift()).then(given));
    await press("Add a computer");
    expect(field("Name")).toBeUndefined();
    await type(SSH, "my-box");
    await submit();
    expect([field("Name")?.value, field(SSH)?.readOnly]).toEqual(["my-box", true]);
    expect(document.activeElement === field("Name")).toBe(true);
    await type("Name", "box");
    await submit();
    expect([asked.at(-1), field("Name"), field(SSH)?.readOnly, alert()]).toEqual([
      ["add", "my-box", "box"],
      undefined,
      false,
      "ssh: gone",
    ]);
  });

  it("can be cancelled while ssh connects, which gives it up", async () => {
    const { asked } = open([], () => new Promise(() => undefined));
    await press("Add a computer");
    await type(SSH, "slow");
    await submit();
    expect(document.querySelector("form")?.textContent).toContain("Connecting…");
    await press("Cancel");
    expect([asked, title()]).toEqual([[["add", "slow", null], ["give-up"]], undefined]);
  });

  it("gives it up where the person goes elsewhere while ssh connects, and only then", async () => {
    const answer = vi.fn<() => Promise<DesktopAnswer>>(() => new Promise(() => undefined));
    const { asked } = open([], answer.mockResolvedValueOnce({ kind: "done" }));
    await press("Add a computer");
    await type(SSH, "my-box");
    await submit();
    await press("Add a computer");
    await type(SSH, "slow");
    await submit();
    expect(asked).toEqual([
      ["add", "my-box", null],
      ["add", "slow", null],
    ]);
    await leaveSettings();
    expect(asked.slice(2)).toEqual([["give-up"]]);
  });

  it("says so where the app gives no answer", async () => {
    open([], () => Promise.reject(new Error("the app can't read what was asked")));
    await press("Add a computer");
    await type(SSH, "my-box");
    await submit();
    expect(alert()).toBe("The app didn't answer. Try again.");
  });
});

describe("editing a computer", () => {
  it("asks the app for both at once, also for a name that was emptied", async () => {
    const { asked } = open([BOX]);
    await press("Edit dev box");
    expect([title(), field("Name")?.value, field(SSH)?.value]).toEqual([
      "Edit dev box",
      "dev box",
      "me@my-box",
    ]);
    await type("Name", "");
    await submit();
    expect([asked, title()]).toEqual([[["edit", "box", "", "me@my-box"]], undefined]);
    await vi.waitFor(() => expect(focused()).toBe("Edit dev box"));
  });

  it("keeps what is typed where nothing was changed, and says why under the address", async () => {
    open([BOX], () => ({ kind: "refused", why: "Mac answers there, not dev box." }));
    await press("Edit dev box");
    await type("Name", "basement");
    await type(SSH, "my-mac");
    await submit();
    expect([alert(), field("Name")?.value, field(SSH)?.value]).toEqual([
      "Mac answers there, not dev box.",
      "basement",
      "my-mac",
    ]);
  });

  it("keeps what is typed while the computer is lost", async () => {
    const { tell } = open([BOX]);
    await press("Edit dev box");
    await type("Name", "half a na");
    await act(async () => tell(desktopComputers({ ...BOX, isAway: true })));
    expect([title(), field("Name")?.value]).toEqual(["Edit dev box", "half a na"]);
  });

  it("removes one only once the person says so, and leaves the focus on the heading", async () => {
    const { asked } = open([BOX]);
    await press("Edit dev box");
    await press("Remove computer…");
    const question = document.querySelector("[role=alertdialog]")?.textContent;
    expect(question).toContain("Remove dev box?ssh me@my-box");
    expect(question).toContain("the settings and the unsent comments of its page here");
    expect(asked).toEqual([]);
    await press("Remove computer");
    expect([asked, title(), focused()]).toEqual([[["remove", "box"]], undefined, "Computers"]);
  });
});

describe("what the person asks for in the app's strip", () => {
  it("opens the window for it, once", async () => {
    const app = appOf([BOX, MAC]);
    const computers = appComputers(app.bridge);
    app.open({ what: "edit", id: "mac" });
    draw(computers);
    expect([title(), computers.asked()]).toEqual(["Edit Mac", null]);
    await press("Cancel");
    await act(async () => app.open({ what: "add" }));
    expect(title()).toBe("Add a computer");
  });

  it("opens nothing for the list itself, nor for what only a newer app asks for", async () => {
    const { open: ask } = open([BOX]);
    await act(async () => ask({ what: "computers" }));
    expect(title()).toBeUndefined();
    await act(async () => void Reflect.apply(ask, null, [{ what: "later" }]));
    expect(title()).toBeUndefined();
    await act(async () => ask({ what: "add" }));
    expect(title()).toBe("Add a computer");
  });

  it("has the list in sight behind that window, wherever Settings was", async () => {
    const seen: unknown[] = [];
    vi.spyOn(Element.prototype, "scrollIntoView").mockImplementation(function (this: Element) {
      seen.push(this.textContent);
    });
    const { open: ask } = open([BOX]);
    const before = [...seen];
    await act(async () => ask({ what: "computers" }));
    await act(async () => ask({ what: "add" }));
    vi.restoreAllMocks();
    expect([before, seen]).toEqual([[], ["Computers", "Computers"]]);
  });

  it("leaves a window that is open as it is, with what is typed in it", async () => {
    const { open: ask } = open([BOX]);
    await press("Edit dev box");
    await type("Name", "half a na");
    await act(async () => ask({ what: "add" }));
    expect([title(), field("Name")?.value]).toEqual(["Edit dev box", "half a na"]);
  });

  it("closes the window of a computer that is removed there", async () => {
    const { tell } = open([BOX]);
    await press("Edit dev box");
    await act(async () => tell(desktopComputers()));
    expect(title()).toBeUndefined();
    await press("Add a computer");
    expect(title()).toBe("Add a computer");
  });
});
