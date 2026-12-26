import { describe, expect, it } from "vitest";
import { follow } from "./follow.ts";

const A = { page: "http://127.0.0.1:7900" };
const B = { page: "http://127.0.0.1:7911" };

function setup() {
  const did: string[] = [];
  let now = 100_000;
  const following = follow({
    open: (page) => did.push(`open ${page}`),
    say: (what) => did.push(`say ${what}`),
    now: () => now,
  });
  const pass = (ms: number) => {
    now += ms;
  };
  return { did, following, pass };
}

describe("follow", () => {
  it("says at once that Bazhen isn't running, once, and opens it when it is", () => {
    const { did, following } = setup();
    for (const found of ["absent", "absent", A, A] as const) following.found(found);
    expect(did).toEqual(["say absent", `open ${A.page}`]);
  });

  it("goes along to another port", () => {
    const { did, following } = setup();
    following.found(A);
    following.found(B);
    expect(did).toEqual([`open ${A.page}`, `open ${B.page}`]);
  });

  it("leaves the page through a restart, and takes it away when Bazhen stays gone", () => {
    const { did, following, pass } = setup();
    following.found(A);
    pass(9_999);
    following.found("absent");
    following.found(A);
    const restarted = [...did];
    pass(10_000);
    following.found("absent");
    expect([restarted, did]).toEqual([[`open ${A.page}`], [`open ${A.page}`, "say absent"]]);
  });

  it("says at once that Bazhen is too old", () => {
    const { did, following } = setup();
    following.found(A);
    following.found("older");
    expect(did).toEqual([`open ${A.page}`, "say older"]);
  });

  it("opens a page again that failed to load", () => {
    const { did, following } = setup();
    following.found(A);
    following.failed();
    following.found(A);
    expect(did).toEqual([`open ${A.page}`, "say absent", `open ${A.page}`]);
  });

  it("opens a page again that stopped, but not one that stops again right away", () => {
    const { did, following, pass } = setup();
    for (const ms of [0, 30_000, 29_999]) {
      following.found(A);
      pass(ms);
      following.stopped();
    }
    following.found(A);
    const opened = `open ${A.page}`;
    expect(did).toEqual([opened, "say stopped", opened, "say stopped", opened, "say stopping"]);
  });

  it("tries a page it gave up once Bazhen was started again", () => {
    const { did, following } = setup();
    for (const found of [A, A] as const) {
      following.found(found);
      following.stopped();
    }
    following.found("absent");
    following.found(A);
    expect(did.slice(-3)).toEqual(["say stopping", "say absent", `open ${A.page}`]);
  });
});
