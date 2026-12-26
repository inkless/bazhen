import { expect, it } from "vitest";
import { ProblemError, UNREACHABLE } from "../client/http.ts";
import type { Problem } from "../client/problem.ts";
import { uploadImageWith } from "./image-upload.ts";
import { fakeStores } from "./stores.fixture.ts";

const pasted = {
  terminalId: "term_a",
  view: "att_b",
  image: new Blob(["picture"]),
  signal: new AbortController().signal,
};

/** What an upload the daemon answers with `reply` comes to. */
const answered = (reply: () => unknown) => uploadImageWith(fakeStores(reply).client)(pasted);

const refusal = (problem: Partial<Problem>) => () => {
  throw new ProblemError({ code: null, message: "refused", retryable: false, ...problem });
};

it("has the daemon keep an image for the view it was pasted in, and answers its file's path", async () => {
  const { client, sent } = fakeStores(() => ({ path: "/run/images/one.png" }));
  const kept = await uploadImageWith(client)(pasted);
  expect([kept, sent]).toEqual([
    { path: "/run/images/one.png" },
    [{ type: "upload", path: "/v1/terminals/term_a/images?view=att_b", body: pasted.image }],
  ]);
});

it("tells a view that may not type and a file that is no picture from every other refusal", async () => {
  const answers = [
    refusal({ code: "conflict" }),
    refusal({ code: "unsupported" }),
    refusal({ message: "the disk is full" }),
    () => {
      throw new Error("cut off");
    },
  ].map(answered);
  expect(await Promise.all(answers)).toEqual([
    { why: "can't type" },
    { why: "not a picture" },
    { why: "failed", message: "the disk is full" },
    { why: "failed", message: UNREACHABLE.message },
  ]);
});
