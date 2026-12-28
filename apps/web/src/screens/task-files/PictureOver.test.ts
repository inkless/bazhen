// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { mounted } from "../needs-you/needs.fixture.ts";
import { settle } from "../tasks/forms.fixture.ts";
import { PictureOver } from "./PictureOver.tsx";
import type { InPage } from "./pictures.ts";
import { PICTURE, fileAt, shelving } from "./task-files.fixture.ts";

const { mount, unmount } = mounted();

/** What the browser says of each picture as it is asked for. */
let says: "load" | "error" = "load";
beforeEach(() => {
  says = "load";
  vi.stubGlobal("Image", function Asked() {
    const image = document.createElement("img");
    Object.defineProperties(image, { naturalWidth: { value: 720 }, naturalHeight: { value: 400 } });
    queueMicrotask(() => act(() => void image.dispatchEvent(new Event(says))));
    return image;
  });
});
afterEach(() => {
  unmount();
  vi.unstubAllGlobals();
});

const answer = shelving(
  [fileAt("cart.png"), fileAt("words.png"), fileAt("huge.png", { bytes: 11 * 1024 * 1024 })],
  { "cart.png": PICTURE, "words.png": "words" },
);

/** What is open over the page for the picture at `path` of LK-214's folder: its name, words and picture's name. */
async function over(path: string, known?: InPage) {
  const page = mount(answer);
  page.render(createElement(PictureOver, { path: `tasks/LK-214/${path}`, known }));
  await settle();
  const dialog = document.querySelector('[role="dialog"]');
  const seen = [
    dialog?.getAttribute("aria-label"),
    dialog?.querySelector('[role="status"]')?.textContent,
    dialog?.querySelector(".lightbox-picture img")?.getAttribute("alt"),
  ];
  const asked = page.fake.sent.filter(({ type }) => type === "file").length;
  unmount();
  return { seen, asked };
}

describe("PictureOver", () => {
  it("shows a picture the page has read without reading it again, and reads any other", async () => {
    const known: InPage = { is: "shown", blob: PICTURE, url: "blob:x", image: new Image() };
    const shown = ["cart.png", undefined, "cart.png"];
    expect(await over("cart.png", known)).toEqual({ seen: shown, asked: 0 });
    expect(await over("cart.png")).toEqual({ seen: shown, asked: 1 });
  });

  it("is one dialog from its reading on, and gives focus back to what had it", async () => {
    const link = document.body.appendChild(document.createElement("button"));
    link.focus();
    const page = mount(answer);
    const dialogs = new Set<Element | null>();
    page.render(createElement(PictureOver, { path: "tasks/LK-214/cart.png", known: undefined }));
    dialogs.add(document.querySelector('[role="dialog"]'));
    await settle();
    dialogs.add(document.querySelector('[role="dialog"]'));
    expect(document.querySelector(".lightbox-picture")).not.toBeNull();
    page.render(null);
    await act(() => new Promise((done) => setTimeout(done, 50)));
    expect([dialogs.size, document.activeElement === link]).toEqual([1, true]);
    link.remove();
  });

  it("says why there is no picture to show", async () => {
    const seen = [
      (await over("gone.png")).seen,
      (await over("words.png")).seen,
      (await over("huge.png")).seen,
    ];
    says = "error";
    seen.push((await over("cart.png")).seen);
    expect(seen).toEqual([
      ["gone.png", "Couldn't read the picture: no such file", undefined],
      ["words.png", "It isn't a picture that can be shown.", undefined],
      ["huge.png", "It is too large to show here: 10 MB is the most.", undefined],
      ["cart.png", "This picture is damaged, so it can't be shown.", undefined],
    ]);
  });
});
