import { describe, expect, it } from "vitest";
import { fakeStores } from "../store/stores.fixture.ts";
import { rowReader } from "./rows.ts";

/** Reads a row whose `size` is a number. */
const schema = {
  safeParse: (raw: unknown) =>
    typeof raw === "object" && raw !== null && "size" in raw && typeof raw.size === "number"
      ? { success: true as const, data: { size: raw.size } }
      : {
          success: false as const,
          error: { issues: [{ path: ["size"], code: "invalid_type", input: raw }] },
        },
};

describe("rowReader", () => {
  it("reads a row once, giving the same object each time", () => {
    const read = rowReader("boxes", schema)(fakeStores().stores);
    const raw = { id: "a", size: 1 };
    expect([read(raw) === read(raw), read(raw)]).toEqual([true, { size: 1 }]);
  });

  it("logs a row it can't read once, by its id and where it failed alone", () => {
    const fake = fakeStores();
    const read = rowReader("boxes", schema)(fake.stores);
    const raw = { id: "a", size: "private" };
    expect([read(raw), read(raw), fake.logged, fake.details]).toEqual([
      null,
      null,
      ["a row of boxes couldn't be read; it's left out"],
      [{ id: "a", issues: [{ path: ["size"], code: "invalid_type" }] }],
    ]);
  });

  it("logs a row it can't read to each app that reads it", () => {
    const readerOf = rowReader("boxes", schema);
    const apps = [fakeStores(), fakeStores()];
    const raw = { id: "a" };
    for (const { stores } of apps) readerOf(stores)(raw);
    expect(apps.map(({ logged }) => logged.length)).toEqual([1, 1]);
  });
});
