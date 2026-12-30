// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { rowsBody } from "../../shell/projects.fixture.ts";
import { presetsAnswer } from "../../subjects/presets.fixture.ts";
import { usePresets } from "../../subjects/presets.ts";
import { thisBazhen, updatesBody } from "../../subjects/updates.fixture.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { DocsLink, WhichFile } from "./WhichFile.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(unmount);

const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 0)));
/** The line of the file `name`, on a screen that reads the presets. */
function Screen({ name }: { readonly name: string }) {
  usePresets(true);
  return createElement(WhichFile, { name });
}

const said = () => document.querySelector(".starts-file")?.textContent;

describe("the file that changes a text", () => {
  it("is said once it is known whether the person has one, by its place under the home folder", async () => {
    const presets = Promise.withResolvers<unknown>();
    const page = mount(() => presets.promise, null);
    page.render(createElement(Screen, { name: "prompts/bazhen.md" }));
    await settle();
    const before = said();
    const rows = rowsBody([]);
    const body = { ...rows, fields: { ...rows.fields, home: "/home/ada" } };
    presets.resolve(presetsAnswer([]));
    await settle();
    act(() => page.fake.view(page.fake.subOf("work.projects"), body));
    expect([before, said()]).toEqual([
      undefined,
      "This text is Bazhen's. A file of yours, ~/.config/bazhen/prompts/bazhen.md, takes its place.",
    ]);
  });

  it("is the person's also where it can't be used, and says why", async () => {
    const problems = [{ file: "prompts/bazhen.md", problem: "it isn't a regular file" }];
    const page = mount(() => presetsAnswer([], { problems }), null);
    page.render(createElement(Screen, { name: "prompts/bazhen.md" }));
    await settle();
    expect(said()).toBe(
      "Your file: /home/ada/.config/bazhen/prompts/bazhen.md. Bazhen can't use it: it isn't a regular file.",
    );
  });
});

describe("a link to the docs", () => {
  it("leads to the page at the version that runs, in a tab of its own", () => {
    const page = mount(() => presetsAnswer([]), null);
    const props = { page: "presets.md", children: "More in the docs" };
    page.render(createElement(DocsLink, props));
    const runs = thisBazhen({ version: "0.1.0" });
    act(() => page.fake.view(page.fake.subOf("updates"), updatesBody(null, "on", runs)));
    const link = document.querySelector("a");
    expect([link?.href, link?.target]).toEqual([
      "https://github.com/inkless/bazhen/blob/v0.1.0/docs/presets.md",
      "_blank",
    ]);
  });
});
