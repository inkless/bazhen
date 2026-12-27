import { describe, expect, it, vi } from "vitest";
import type { ReadOptions } from "../client/client.ts";
import { createChanges } from "./changes.ts";

const answer = (folder: string) => ({ folder, inRepository: true, repositories: [] });

/** The store over a client that settles each read, in the order asked, as a test says. */
function changes() {
  const asked: { path: string; options?: ReadOptions | undefined }[] = [];
  const reads: PromiseWithResolvers<unknown>[] = [];
  const store = createChanges({
    get: (path, schema, options) => {
      asked.push({ path, options });
      const read = Promise.withResolvers<unknown>();
      reads.push(read);
      return read.promise.then((made) => schema.parse(made));
    },
  });
  const of = (agentId = "a") => store.current().get(agentId);
  const settle = async (at: number, how: { data: unknown } | { error: Error }) => {
    if ("data" in how) reads[at]?.resolve(how.data);
    else reads[at]?.reject(how.error);
    await vi.waitFor(() =>
      expect(asked[at]?.options?.signal?.aborted || !of()?.isReading).toBe(true),
    );
  };
  return { store, asked, of, settle };
}

describe("createChanges", () => {
  it("keeps where each agent's changes show, telling its watchers until they stop", () => {
    const { store, of } = changes();
    const wake = vi.fn<() => void>();
    const stop = store.watch(wake);
    store.show("a", "half");
    stop();
    store.show("a", "full");
    expect([of("a")?.shown, of("b"), wake.mock.calls.length]).toEqual(["full", undefined, 1]);
  });

  it("reads an agent's changes, and says so until they are there", async () => {
    const { store, asked, of, settle } = changes();
    store.read("a");
    const during = of();
    await settle(0, { data: answer("/one") });
    expect([asked[0]?.path, during?.isReading, of()]).toEqual([
      "/v1/agents/a/changes",
      true,
      { shown: "hidden", data: answer("/one"), failure: null, isReading: false },
    ]);
  });

  it("keeps the same object for an answer that says the same", async () => {
    const { store, of, settle } = changes();
    store.read("a");
    await settle(0, { data: answer("/one") });
    const first = of()?.data;
    store.read("a");
    await settle(1, { data: answer("/one") });
    expect(of()?.data).toBe(first);
  });

  it("keeps what was read when it can't be read again, and says why until it can", async () => {
    const { store, of, settle } = changes();
    store.read("a");
    await settle(0, { data: answer("/one") });
    store.read("a");
    await settle(1, { error: new Error("no answer") });
    const failed = of();
    store.read("a");
    await settle(2, { data: answer("/two") });
    expect([failed?.data?.folder, failed?.failure, of()?.failure]).toEqual([
      "/one",
      "no answer",
      null,
    ]);
  });

  it("takes the last read's answer alone, whichever comes first", async () => {
    const { store, asked, of, settle } = changes();
    store.read("a");
    store.read("a");
    await settle(1, { data: answer("/new") });
    await settle(0, { data: answer("/old") });
    expect([asked[0]?.options?.signal?.aborted, of()?.data?.folder]).toEqual([true, "/new"]);
  });
});
