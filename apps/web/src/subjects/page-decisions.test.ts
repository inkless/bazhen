// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { type Asks, mayAsk, usePageDecisions } from "./page-decisions.ts";
import { fakeSubjects } from "./subjects.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

const ready = (address: string) => ({ status: "ready", data: { address } });

describe("usePageDecisions", () => {
  it("reads what the page asks once it is wanted, and never gives another page's", async () => {
    const fake = fakeSubjects((path) => ({
      address: path.replace("/v1/notebook-decisions/", ""),
      decisions: [],
      mistakes: [],
    }));
    const root = createRoot(document.createElement("div"));
    roots.push(root);
    const seen: Asks["read"][] = [];
    const Probe = ({ address, isWanted }: { address: string; isWanted: boolean }) => {
      seen.push(usePageDecisions(address, isWanted).read);
      return null;
    };
    const draw = async (address: string, isWanted: boolean) => {
      const probe = createElement(Probe, { address, isWanted });
      seen.length = 0;
      await act(async () => root.render(createElement(fake.Provide, null, probe)));
      return [seen[0], seen.at(-1)];
    };
    const reading = { status: "reading" };
    expect(await draw("a%20b.html", false)).toEqual([reading, reading]);
    expect(await draw("a%20b.html", true)).toMatchObject([reading, ready("a%20b.html")]);
    expect(await draw("c.html", true)).toMatchObject([reading, ready("c.html")]);
    expect(fake.sent).toEqual([
      { type: "get", path: "/v1/notebook-decisions/a%20b.html" },
      { type: "get", path: "/v1/notebook-decisions/c.html" },
    ]);
  });
});

describe("mayAsk", () => {
  it("is so for a text with a mark in it, however it is written", () => {
    const texts = ["<p DATA-Decision=x>", "<p data-option=x>", "<p data-optional>", "<p>data"];
    expect(texts.map(mayAsk)).toEqual([true, true, true, false]);
  });
});
