import { describe, expect, it } from "vitest";
import { originAt } from "./address.ts";

describe("originAt", () => {
  it("reads an address on this computer, with or without its scheme, path and spaces", () => {
    expect([
      originAt("127.0.0.1:7900"),
      originAt(" http://127.0.0.1:7901/tasks?x=1 "),
      originAt("localhost:7900"),
      originAt("[::1]:7900"),
    ]).toEqual([
      "http://127.0.0.1:7900",
      "http://127.0.0.1:7901",
      "http://localhost:7900",
      "http://[::1]:7900",
    ]);
  });

  it.each([
    "example.com:7900",
    "192.168.1.4:7900",
    "0.0.0.0:7900",
    "127.0.0.1.example.com:7900",
    "localhost.example.com",
    "http://127.0.0.1:7900@example.com/",
    "http://me:secret@127.0.0.1:7900/",
    "https://127.0.0.1:7900",
    "file:///etc/passwd",
    "javascript:alert(1)",
    "127.0.0.1:79000",
    "",
  ])("refuses %j", (typed) => {
    expect(originAt(typed)).toBeNull();
  });
});
