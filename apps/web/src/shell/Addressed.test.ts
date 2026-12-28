// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { Addressed, type AddressedProps } from "./Addressed.tsx";
import { DestinationContext, NotebookContext, destinationOf } from "./addresses.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

let unmount = () => {};
afterEach(() => unmount());

const SERVED = "http://127.0.0.1:7900";
const DESIGN = "/notebook/projects/lark/tasks/LK-1/design.html";

const leadsTo = (address: string) =>
  destinationOf(address, { origin: "https://tunnel.example", served: SERVED });

const NOTEBOOK = "/home/dev/my notebook";

/** `props` drawn on a page opened through a tunnel, which knows where the `notebook` is or not. */
function draw(props: AddressedProps, notebook: string | null = NOTEBOOK) {
  window.history.replaceState(null, "", "/needs-you");
  const element = document.body.appendChild(document.createElement("p"));
  const root = createRoot(element);
  act(() =>
    root.render(
      createElement(
        NotebookContext,
        { value: notebook },
        createElement(DestinationContext, { value: leadsTo }, createElement(Addressed, props)),
      ),
    ),
  );
  unmount = () => {
    act(() => root.unmount());
    element.remove();
  };
  return element;
}

const linksIn = (element: Element) =>
  [...element.querySelectorAll("a")].map((a) => [a.textContent, a.getAttribute("href"), a.target]);

describe("the addresses in what someone wrote", () => {
  it("lead to a page of this Bazhen in place, with the way back, whatever name the app was opened under", () => {
    const element = draw({ text: `Design: ${SERVED}${DESIGN}. Yes?` });
    expect(element.textContent).toBe("Design: LK-1/design.html. Yes?");
    expect(linksIn(element)).toEqual([["LK-1/design.html", DESIGN, ""]]);
    act(() => element.querySelector("a")?.click());
    expect([window.location.pathname, window.history.state]).toEqual([
      DESIGN,
      { from: "/needs-you" },
    ]);
  });

  it("lead to a site in a tab of its own, and say the whole address as the browser reads it", () => {
    const element = draw({ text: "See https://\u0430.example/x?y=1#z, or https://b.example/a." });
    const sites = ["https://xn--80a.example/x?y=1#z", "https://b.example/a"];
    expect(linksIn(element)).toEqual(sites.map((site) => [site, site, "_blank"]));
    expect(element.querySelector("a")?.rel).toBe("noopener noreferrer");
    expect(element.textContent).toBe(`See ${sites.join(", or ")}.`);
  });

  it.each([
    ["has none", "Keep design.html, **both** or <b>neither</b>?"],
    ["names no page here", `Is ${SERVED}/v1/state right?`],
    ["hides whose it is", "Is https://bazhen.example@evil.example/ right?"],
    ["isn't of the web", "Is javascript:alert(1) or file:///etc/passwd right?"],
    ["is too long", `Is https://a.example/${"x".repeat(2048)} right?`],
  ])("are only words where the text %s", (_, text) => {
    const element = draw({ text });
    expect([element.innerHTML.includes("<a"), element.textContent]).toEqual([false, text]);
  });

  it("are links where they are a file's whole path in the notebook, or a folder's", () => {
    const at = `${NOTEBOOK}/projects/lark`;
    const text = `See ${at}/tasks/LK-1/a/é.html:12, "${at}/plan.md". (${at}/tasks/LK-1/a/) https://a.example/x`;
    const element = draw({ text });
    expect(element.textContent).toBe(
      'See LK-1/a/é.html:12, "lark/plan.md". (LK-1/a/) https://a.example/x',
    );
    expect(linksIn(element)).toEqual([
      ["LK-1/a/é.html", "/notebook/projects/lark/tasks/LK-1/a/%C3%A9.html", ""],
      ["lark/plan.md", "/notebook/projects/lark/plan.md", ""],
      ["LK-1/a/", "/notebook/projects/lark/tasks/LK-1/a/", ""],
      ["https://a.example/x", "https://a.example/x", "_blank"],
    ]);
  });

  it("are only words where they are a path and nobody said where the notebook is", () => {
    expect(linksIn(draw({ text: `${NOTEBOOK}/plan.md` }, null))).toEqual([]);
  });

  it("are only words where the text is cut within one, or may be", () => {
    const start = "https://a.example/x or";
    const cut = [`${start} https://b.example/tas`, `${start} https://b.example/design.`];
    expect(cut.map((text) => linksIn(draw({ text, isCut: true })).length)).toEqual([1, 1]);
    expect(cut.map((text) => linksIn(draw({ text })).length)).toEqual([2, 2]);
    expect(linksIn(draw({ text: `See ${NOTEBOOK}/plan.md`, isCut: true }))).toEqual([]);
  });
});
