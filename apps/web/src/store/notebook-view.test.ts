import { describe, expect, it, vi } from "vitest";
import { createNotebookView, NOTEBOOK_VIEW_KEY } from "./notebook-view.ts";

/** A device's storage, holding `kept` as what was stored of the notebook. */
function memory(kept?: unknown) {
  const items = new Map<string, string>();
  if (kept !== undefined) {
    items.set(NOTEBOOK_VIEW_KEY, typeof kept === "string" ? kept : JSON.stringify(kept));
  }
  return {
    read: (key: string) => items.get(key) ?? null,
    write: (key: string, value: string) => void items.set(key, value),
  };
}

const read = (kept: unknown) => createNotebookView(memory(kept)).current();

describe("createNotebookView", () => {
  it("starts at the latest with every folder closed, and as wide as is usual", () => {
    const view = createNotebookView(memory());
    expect(view.current()).toEqual({ width: null, answersWidth: null, views: {} });
    expect(view.of("all")).toEqual({ shows: "latest", open: [] });
  });

  it("keeps what is shown and the open folders of each project apart, over a reload", () => {
    const storage = memory();
    const view = createNotebookView(storage);
    view.show("project:larkspur", "folders");
    view.open("project:larkspur", ["projects/larkspur/tasks/"]);
    view.open("all", ["projects/quince/"]);
    view.size(320);
    view.sizeAnswers(420);
    const again = createNotebookView(storage);
    expect(["project:larkspur", "all", "none"].map(again.of)).toEqual([
      { shows: "folders", open: ["projects/larkspur/tasks/"] },
      { shows: "latest", open: ["projects/quince/"] },
      { shows: "latest", open: [] },
    ]);
    expect(again.current()).toMatchObject({ width: 320, answersWidth: 420 });
  });

  it("forgets the width a person takes back", () => {
    const view = createNotebookView(memory({ width: 320 }));
    view.size(null);
    expect(view.current().width).toBeNull();
  });

  it.each([
    ["not json", "nonsense {"],
    ["no object", 7],
    ["parts of other kinds", { width: "wide", views: { all: { shows: "tree", open: "x" } } }],
    ["a width under the least", { width: 199, answersWidth: 299 }],
  ])("reads %s as nothing kept", (_, kept) => {
    const view = createNotebookView(memory(kept));
    const { width, answersWidth } = view.current();
    expect([width, answersWidth]).toEqual([null, null]);
    expect(view.of("all")).toEqual({ shows: "latest", open: [] });
  });

  it("reads each part by itself, and drops what isn't a folder's id", () => {
    const { views } = read({ views: { all: { shows: "folders", open: ["a/", 7, null] } } });
    expect(views).toEqual({ all: { shows: "folders", open: ["a/"] } });
  });

  it("keeps the folders opened last, and the projects changed last, past the most", () => {
    const storage = memory();
    const view = createNotebookView(storage);
    view.open(
      "all",
      Array.from({ length: 501 }, (_, i) => `${i}/`),
    );
    for (let i = 0; i < 101; i += 1) view.show(`project:${i}`, "folders");
    const again = createNotebookView(storage);
    expect(Object.keys(again.current().views)).toHaveLength(100);
    expect([again.of("all"), again.of("project:0")]).toEqual([
      { shows: "latest", open: [] },
      { shows: "latest", open: [] },
    ]);
    view.open(
      "all",
      Array.from({ length: 501 }, (_, i) => `${i}/`),
    );
    expect([view.of("all").open.length, view.of("all").open[0]]).toEqual([500, "1/"]);
  });

  it("changes one part of what another window keeps too, and nothing that this one shows", () => {
    const storage = memory();
    const [one, other] = [createNotebookView(storage), createNotebookView(storage)];
    one.size(320);
    one.show("all", "folders");
    one.open("project:quince", ["projects/quince/"]);
    other.open("all", ["reading/"]);
    expect([other.current().width, other.of("all").shows]).toEqual([null, "latest"]);
    const { width, views } = createNotebookView(storage).current();
    expect([width, views]).toEqual([
      320,
      {
        "project:quince": { shows: "latest", open: ["projects/quince/"] },
        all: { shows: "folders", open: ["reading/"] },
      },
    ]);
  });

  it("tells those who watch of each change, and of nothing else", () => {
    const view = createNotebookView(memory());
    const wake = vi.fn<() => void>();
    const stop = view.watch(wake);
    view.show("all", "folders");
    view.show("all", "folders");
    view.size(null);
    stop();
    view.show("all", "latest");
    expect(wake).toHaveBeenCalledTimes(1);
  });
});
