// @vitest-environment happy-dom
import { TERMINAL_IMAGE_MAX_BYTES } from "@bazhen/protocol/web";
import { afterEach, expect, it } from "vitest";
import { ctrlV, pasteOf, picture } from "./image-paste.fixture.ts";
import {
  type PastedImage,
  type Refused,
  type UploadImage,
  asDropped,
  takePastes,
} from "./image-paste.ts";

afterEach(() => document.body.replaceChildren());

type Answer = string | Refused;

const settle = () => new Promise<void>((resolve) => void setTimeout(resolve));

const sized = (size: number) => Object.defineProperty(picture(), "size", { value: size });

/** A terminal's box, and what a paste in it did, with each upload answered by the test. */
function pasting({ keeps = true, sends = true, byCtrlV = true } = {}) {
  const host = document.body.appendChild(document.createElement("div"));
  const did: string[] = [];
  const told: (PastedImage | null)[] = [];
  const signals: AbortSignal[] = [];
  const answers: ((answer: Answer) => void)[] = [];
  const upload = (image: Blob, signal: AbortSignal) => {
    did.push(`upload ${image instanceof File ? image.name : ""}`);
    signals.push(signal);
    return new Promise<Awaited<ReturnType<UploadImage>>>((resolve) => {
      answers.push((answer) => resolve(typeof answer === "string" ? { path: answer } : answer));
    });
  };
  const pastes = takePastes(host, {
    pastesByCtrlV: () => byCtrlV,
    upload: () => (keeps ? upload : null),
    began: () => {
      did.push("hold");
      return () => did.push("release");
    },
    paste: (path) => {
      did.push(`paste ${path}`);
      return sends;
    },
    sendKey: () => did.push("key"),
    tell: (now) => told.push(now),
  });
  host.addEventListener("paste", () => did.push("left to the terminal"));
  return {
    did,
    told,
    signals,
    pastes,
    paste: async (...held: Parameters<typeof pasteOf>) => {
      host.dispatchEvent(pasteOf(...held));
      await settle();
    },
    ctrlV: async (...held: Parameters<typeof pasteOf>) => {
      pastes.takesKey(ctrlV());
      host.dispatchEvent(pasteOf(...held));
      await settle();
    },
    key: () => host.dispatchEvent(new KeyboardEvent("keydown", { key: "a" })),
    answer: async (answer: Answer) => {
      answers.shift()?.(answer);
      await settle();
    },
  };
}

it("pastes an image at Ctrl+V also beside a text, a text alone as the terminal does, and else the key", async () => {
  const did = [];
  for (const held of [
    { images: [picture()] },
    { images: [picture()], text: "one" },
    { text: "one" },
    { images: [picture("a.txt", "text/plain")] },
    {},
  ]) {
    const t = pasting();
    await t.ctrlV(held);
    did.push(t.did);
  }
  expect(did).toEqual([
    ["hold", "upload one.png"],
    ["hold", "upload one.png"],
    ["left to the terminal"],
    ["key"],
    ["key"],
  ]);
});

it("pastes an image from any other paste only where there is no text with it", async () => {
  const t = pasting();
  await t.paste({ images: [picture()], text: "one" });
  await t.paste({});
  await t.paste({ images: [picture()] });
  expect(t.did).toEqual(["left to the terminal", "left to the terminal", "hold", "upload one.png"]);
});

it("leaves an image to the terminal where nothing keeps one, and sends Ctrl+V as a key", async () => {
  const t = pasting({ keeps: false });
  await t.paste({ images: [picture()] });
  await t.ctrlV({ images: [picture()] });
  expect(t.did).toEqual(["left to the terminal", "key"]);
});

it("leaves the browser Ctrl+V alone, in any layout, and drops it held down", () => {
  const { pastes } = pasting();
  const repeated = ctrlV({ repeat: true });
  const taken = [
    ctrlV(),
    ctrlV({ key: "м" }),
    ctrlV({ shiftKey: true }),
    ctrlV({ altKey: true }),
    ctrlV({ metaKey: true }),
    ctrlV({ ctrlKey: false }),
    ctrlV({ key: "c", keyCode: 67 }),
    repeated,
  ].map((event) => [pastes.takesKey(event), event.defaultPrevented]);
  expect(taken).toEqual([
    [true, false],
    [true, false],
    [false, false],
    [false, false],
    [false, false],
    [false, false],
    [false, false],
    [true, true],
  ]);
  expect(pasting({ byCtrlV: false }).pastes.takesKey(ctrlV())).toBe(false);
});

it("keeps the terminal until an image is pasted, and pastes each after the one before it", async () => {
  const t = pasting();
  await t.paste({ images: [picture("one.png"), picture("two.png")] });
  await t.answer("/one.png");
  await t.answer("/two.png");
  expect([t.did, t.told]).toEqual([
    [
      "hold",
      "hold",
      "upload one.png",
      "paste /one.png",
      "release",
      "upload two.png",
      "paste /two.png",
      "release",
    ],
    ["uploading", null],
  ]);
});

it("says why an image wasn't kept, pastes nothing for it, and gives the terminal up", async () => {
  const t = pasting();
  await t.paste({ images: [picture()] });
  await t.answer({ why: "failed", message: "the disk is full" });
  expect([t.did, t.told]).toEqual([
    ["hold", "upload one.png", "release"],
    ["uploading", { why: "failed", message: "the disk is full" }],
  ]);
});

it("says so where the terminal took no path", async () => {
  const t = pasting({ sends: false });
  await t.paste({ images: [picture()] });
  await t.answer("/one.png");
  expect(t.told).toEqual(["uploading", { why: "can't type" }]);
});

it("uploads an image as large as may be, and none larger", async () => {
  const t = pasting();
  await t.paste({ images: [sized(TERMINAL_IMAGE_MAX_BYTES + 1)] });
  const larger = [t.did.slice(), t.told.at(-1)];
  await t.paste({ images: [sized(TERMINAL_IMAGE_MAX_BYTES)] });
  expect([larger, t.did.at(-1)]).toEqual([
    [["hold", "release"], { why: "too large" }],
    "upload one.png",
  ]);
});

it("says of an image that wasn't pasted once the ones after it are, until the next key", async () => {
  const t = pasting();
  await t.paste({ images: [picture("one.png"), picture("two.png")] });
  await t.answer({ why: "not a picture" });
  t.key();
  const during = t.told.at(-1);
  await t.answer("/two.png");
  const after = t.told.at(-1);
  t.key();
  expect([during, after, t.told.at(-1)]).toEqual(["uploading", { why: "not a picture" }, null]);
});

it("gives up what is uploading once its terminal is closed, and says nothing more", async () => {
  const t = pasting();
  await t.paste({ images: [picture("one.png"), picture("two.png")] });
  t.pastes.release();
  await t.answer({ why: "failed", message: "aborted" });
  expect([t.signals.map((s) => s.aborted), t.did.includes("upload two.png"), t.told]).toEqual([
    [true],
    false,
    ["uploading"],
  ]);
});

it("writes a path as one word, whatever is in it", () => {
  expect(["/run/user/1000/a-b_c.png", "/Users/é/It's (1) $x.png"].map(asDropped)).toEqual([
    "/run/user/1000/a-b_c.png",
    "/Users/é/It\\'s\\ \\(1\\)\\ \\$x.png",
  ]);
});
