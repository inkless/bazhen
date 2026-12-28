import { ErrorCode, HealthStatus } from "@bazhen/protocol/web";
import { describe, expect, it } from "vitest";
import { ProblemError, RETRYABLE, UNREADABLE, againInMs, readBody, refusal } from "./http.ts";

const said = (error: string) => JSON.stringify({ error, message: `it said ${error}` });

/** What `readBody` gives for `text`, or the problem it throws. */
function problemOf(text: string) {
  try {
    return readBody(text, HealthStatus);
  } catch (err) {
    return err instanceof ProblemError ? err.problem : err;
  }
}

describe("refusal", () => {
  it("keeps the daemon's code and words, the programs a busy refusal found, and what is wrong by field", () => {
    const busy = [{ program: "vim", terminalId: "term_0190a1b2c3d47e5f8a0b1c2d3e4f5a6b" }];
    const fields = [{ field: "folder", message: "no folder" }];
    expect([
      refusal(409, said("conflict")),
      refusal(503, said("unavailable")),
      refusal(409, JSON.stringify({ error: "busy", message: "vim is running", busy })),
      refusal(400, JSON.stringify({ error: "invalid_request", message: "no folder", fields })),
      refusal(503, JSON.stringify({ error: "unavailable", message: "it stays", closing: "later" })),
    ]).toEqual([
      { code: "conflict", message: "it said conflict", retryable: false },
      { code: "unavailable", message: "it said unavailable", retryable: true },
      { code: "busy", message: "vim is running", retryable: false, busy },
      { code: "invalid_request", message: "no folder", retryable: false, fields },
      { code: "unavailable", message: "it stays", retryable: true, closing: "later" },
    ]);
  });

  it("says only an unavailable or rate-limited daemon may take the same request later", () => {
    const retryable = ErrorCode.options.filter((code) => refusal(400, said(code)).retryable);
    expect([retryable, [...RETRYABLE]]).toEqual([
      ["unavailable", "rate_limited"],
      ["unavailable", "rate_limited"],
    ]);
  });

  it("falls back to the status when the daemon said nothing it can read", () => {
    expect([
      refusal(400, ""),
      refusal(502, "<html>bad gateway</html>"),
      refusal(429, ""),
      refusal(409, JSON.stringify({ error: "no_such_code", message: "?" })),
    ]).toEqual([
      { code: null, message: "the daemon refused the request (400)", retryable: false },
      { code: null, message: "the daemon refused the request (502)", retryable: true },
      { code: null, message: "the daemon refused the request (429)", retryable: true },
      { code: null, message: "the daemon refused the request (409)", retryable: false },
    ]);
  });
});

const wait = (status: number, headers: Record<string, string>) =>
  againInMs(new Response(null, { status, headers }));

describe("againInMs", () => {
  it("takes how long to wait from a 503 that says so alone", () => {
    expect([
      wait(503, { "retry-after": "2" }),
      wait(503, {}),
      wait(503, { "retry-after": "soon" }),
      wait(429, { "retry-after": "60" }),
    ]).toEqual([2_000, null, null, null]);
  });
});

describe("readBody", () => {
  it("reads a body its schema accepts, and turns any other into an unreadable problem", () => {
    expect(['"ok"', '"down"', "{", ""].map(problemOf)).toEqual([
      "ok",
      UNREADABLE,
      UNREADABLE,
      UNREADABLE,
    ]);
  });
});
