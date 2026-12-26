import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { readAddress, writeAddress } from "./address-file.ts";

let dir = "";
beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), "bazhen-electron-"));
});
afterEach(() => {
  rmSync(dir, { recursive: true });
});

describe("the address file", () => {
  it("gives back the address written last, in a folder not made yet", () => {
    const file = join(dir, "Bazhen", "address.json");
    writeAddress(file, "http://127.0.0.1:7901");
    writeAddress(file, "http://[::1]:7902");
    expect(readAddress(file)).toBe("http://[::1]:7902");
  });

  it("gives Bazhen's own address where none was written", () => {
    expect(readAddress(join(dir, "address.json"))).toBe("http://127.0.0.1:7900");
  });

  it.each([
    `{"origin":"https://example.com"}`,
    `{"origin":7}`,
    `{}`,
    `null`,
    `{"origin":"http://127.0`,
  ])("gives Bazhen's own address in place of %s", (text) => {
    const file = join(dir, "address.json");
    writeFileSync(file, text);
    expect(readAddress(file)).toBe("http://127.0.0.1:7900");
  });
});
