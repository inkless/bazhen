// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { Rename } from "./Rename.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

const check = (typed: string) => (typed === "bad" ? { problem: "Not that." } : { name: typed });

/** Opens the rename of "api", and gives what it asked for; each ask is answered by `answer`. */
function open(answer: () => Promise<string | null> = () => Promise.resolve(null)) {
  const asked: string[] = [];
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const onRename = (name: string) => {
    asked.push(name);
    return answer();
  };
  const props = { name: "api", label: "Rename it", check, onRename, children: "api" };
  act(() => root.render(createElement(Rename<string>, props)));
  act(() => document.querySelector("button")?.click());
  return asked;
}

function type(name: string) {
  const input = document.querySelector("input");
  act(() => {
    // Through the prototype, past React's own tracking of the value, as typing sets it.
    if (input !== null) Reflect.set(HTMLInputElement.prototype, "value", name, input);
    input?.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

/** Types `name` in the field and saves it, letting the answer land. */
async function save(name: string) {
  type(name);
  await act(async () => {
    document
      .querySelector("form")
      ?.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    await Promise.resolve();
  });
}

const refuses = () => Promise.resolve("no");

const problem = () => document.querySelector("form [role=alert]")?.textContent;

describe("Rename", () => {
  it("asks for the name without its outer spaces, then gives focus back to Rename", async () => {
    const asked = open();
    await save(" web ");
    expect([asked, document.querySelector("form"), document.activeElement?.textContent]).toEqual([
      ["web"],
      null,
      "Rename",
    ]);
  });

  it("says why a name can't be one, and asks nothing", async () => {
    const asked = open();
    await save("bad");
    expect([asked, problem()]).toEqual([[], "Not that."]);
  });

  it("says why a name is refused, until another is typed", async () => {
    open(() => Promise.resolve("web is taken."));
    await save("web");
    const said = problem();
    type("web2");
    expect([said, problem()]).toEqual(["web is taken.", undefined]);
  });

  it("closes, asking nothing, when the name is as it was", async () => {
    const asked = open();
    await save("api ");
    expect([asked, document.querySelector("form")]).toEqual([[], null]);
  });

  it("cancels on Escape, and starts from the old name again", async () => {
    const asked = open();
    type("web");
    const escape = new KeyboardEvent("keydown", { key: "Escape", bubbles: true });
    act(() => void document.querySelector("input")?.dispatchEvent(escape));
    const { activeElement } = document;
    act(() => document.querySelector("button")?.click());
    expect([asked, activeElement?.textContent, document.querySelector("input")?.value]).toEqual([
      [],
      "Rename",
      "api",
    ]);
  });

  it("goes by the words it is given, on its button and in its field", () => {
    const root = createRoot(document.body.appendChild(document.createElement("div")));
    roots.push(root);
    const words = { label: "Set it", verb: "Set", field: "Folder", placeholder: "notes/size" };
    const props = { name: "", check, onRename: refuses, children: "none", ...words };
    act(() => root.render(createElement(Rename<string>, props)));
    const button = document.querySelector("button");
    act(() => button?.click());
    const input = document.querySelector("input");
    expect([button?.textContent, input?.getAttribute("aria-label"), input?.placeholder]).toEqual([
      "Set",
      "Folder",
      "notes/size",
    ]);
  });

  it("can be saved again after a rename that failed", async () => {
    const asked = open(() => Promise.reject(new Error("offline")));
    await save("web");
    await save("web");
    expect(asked).toEqual(["web", "web"]);
  });

  it("takes no second save while one is on its way", async () => {
    const asked = open(() => new Promise(() => undefined));
    await save("web");
    await save("web");
    expect(asked).toEqual(["web"]);
  });
});
