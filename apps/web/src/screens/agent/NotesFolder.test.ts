// @vitest-environment happy-dom
import { act } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { NotesFolder, type NotesFolderProps } from "./NotesFolder.tsx";
import { clear, draw } from "./page.fixture.ts";

afterEach(clear);

/** The folder's line, `over` a folder set on an agent of project lark, and what it asked to set. */
function line(over: Partial<NotesFolderProps> = {}) {
  const asked: (string | null)[] = [];
  const onSet = (folder: string | null) => {
    asked.push(folder);
    return Promise.resolve(null);
  };
  const set = { folder: "lark/size", presetFolder: null, isEmpty: false, project: "lark", onSet };
  const { box } = draw(NotesFolder, { ...set, ...over });
  const button = () => box.querySelector("button");
  const open = () => {
    act(() => button()?.click());
    return box.querySelector("input");
  };
  const save = async (typed: string) => {
    const input = open();
    act(() => {
      if (input !== null) Reflect.set(HTMLInputElement.prototype, "value", typed, input);
      input?.dispatchEvent(new Event("input", { bubbles: true }));
    });
    const submit = new Event("submit", { bubbles: true, cancelable: true });
    await act(async () => void box.querySelector("form")?.dispatchEvent(submit));
  };
  return { box, asked, button, open, save, note: () => box.querySelector(".rename-note") };
}

const NOTE = "A project, then a folder in it. The agent is told, and no file is moved.";

describe("NotesFolder", () => {
  it.each([
    { folder: null, shows: "No folder", button: "Set", starts: "" },
    { folder: "lark/size", shows: "lark/size", button: "Change", starts: "lark/size" },
  ])("shows $shows with $button, whose field starts with it", ({ folder, shows, ...rest }) => {
    const { box, button, open } = line({ folder });
    const said = [box.textContent, button()?.textContent];
    expect([said, open()?.value]).toEqual([[`${shows}${rest.button}`, rest.button], rest.starts]);
  });

  it.each([
    { folder: null, presetFolder: null, ends: "" },
    { folder: "lark/size", presetFolder: null, ends: " Empty for none." },
    {
      folder: "lark/size",
      presetFolder: "lark/leads/wren",
      ends: " Empty for its preset's, lark/leads/wren.",
    },
  ])("says what an empty field does for $folder over $presetFolder", ({ ends, ...has }) => {
    const { open, note } = line(has);
    open();
    expect(note()?.textContent).toBe(`${NOTE}${ends}`);
  });

  it("asks for what was typed, and for none where that is nothing", async () => {
    const { asked, save } = line();
    await save(" notes/size ");
    await save(" ");
    expect(asked).toEqual(["notes/size", null]);
  });

  it("gives a project's folder as its example, the agent's own where it has one", () => {
    const examples = ["lark", null].map((project) => line({ folder: null, project }).open());
    expect(examples.map((input) => input?.placeholder)).toEqual(["lark/notes/size", "notes/size"]);
  });

  it("only shows the folder where it can't be set", () => {
    const { box, button } = line({ onSet: undefined, isEmpty: true });
    expect([box.textContent, button()]).toEqual(["lark/sizenothing in it yet", null]);
  });
});
