// @vitest-environment happy-dom
import { afterEach, expect, it } from "vitest";
import { openFrame } from "./frame.ts";

afterEach(() => document.body.replaceChildren());

const frames = () => [...document.querySelectorAll("iframe")];
/** What a message from the first frame comes from. */
const inFrame = () => frames()[0]?.contentWindow ?? null;
const said = (source: Window | null, data: unknown) =>
  window.dispatchEvent(new MessageEvent("message", { source, data }));

// What the browser holds it to is tests/e2e/gallery.spec.ts's to say.
it("opens a frame nobody sees, which may run a script and nothing else, and takes it away", async () => {
  const place = await openFrame("<p>x</p>", () => {});
  expect(
    frames().map((frame) => [frame.hidden, frame.getAttribute("sandbox"), frame.srcdoc]),
  ).toEqual([[true, "allow-scripts", "<p>x</p>"]]);
  place.close();
  expect(frames()).toEqual([]);
});

it("hears its frame alone, until it is taken away", async () => {
  const heard: unknown[] = [];
  const place = await openFrame("", (what) => heard.push(what));
  const inside = inFrame();
  said(window, "the page's own");
  said(null, "nobody's");
  said(inside, "its frame's");
  document.body.replaceChildren();
  said(null, "nobody's, as the frame is gone");
  place.close();
  said(inside, "a frame's that is gone");
  expect([inside === null, heard]).toEqual([false, ["its frame's"]]);
});

it("leaves nothing that listens once it is taken away", async () => {
  const place = await openFrame("", () => {});
  place.close();
  let reads = 0;
  const late = new MessageEvent("message");
  Object.defineProperty(late, "source", {
    get: () => {
      reads += 1;
      return null;
    },
  });
  window.dispatchEvent(late);
  expect(reads).toBe(0);
});
