import { EventEmitter } from "node:events";
import { chmodSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { PassThrough } from "node:stream";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { found, heardOut, putHere, started, startedBy } from "./starting.ts";

let dir = "";
beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), "bazhen-starting-"));
});
afterEach(() => {
  rmSync(dir, { recursive: true, force: true });
});

/** A `bazhen` that is this script. */
function bazhen(script: string): string {
  const program = join(dir, "bazhen");
  writeFileSync(program, `#!/bin/sh\n${script}\n`);
  chmodSync(program, 0o700);
  return program;
}
const none = () => undefined;
const SOCKET = "/run/user/1000/bazhen/bazhen.sock";
const answer = (more: object = {}) =>
  JSON.stringify({ socket: SOCKET, page: "http://127.0.0.1:7900", already: false, ...more });

describe("a start of Bazhen", () => {
  it("asks for the person's own environment, and gives the socket it is told", async () => {
    const told = `[ "$*" = "start --login-env" ] && echo '${answer()}'`;
    expect(await started(bazhen(told), none)).toEqual({
      kind: "runs",
      socket: SOCKET,
      warning: null,
    });
  });

  it("tells what is said for the person as it comes", async () => {
    const heard: string[] = [];
    const slow = `echo one >&2; sleep 0.3; echo two >&2; echo '${answer()}'`;
    await started(bazhen(slow), (said) => heard.push(said));
    expect(heard).toEqual(["one\n", "one\ntwo\n"]);
  });

  it("that fails gives the reason word for word", async () => {
    const refused = "echo 'BAZHEN_HOME must be an absolute path, not rel' >&2; exit 1";
    expect(await started(bazhen(refused), none)).toEqual({
      kind: "failed",
      why: "BAZHEN_HOME must be an absolute path, not rel",
    });
  });

  it("goes by its code before its answer", () => {
    expect(startedBy({ code: 1, answer: answer(), said: "" })).toEqual({
      kind: "failed",
      why: "It ended without saying why.",
    });
  });

  it.each([
    ["nothing", ""],
    ["no JSON", "bazhen is running"],
    ["no socket", "{}"],
    ["a socket that is no whole path", '{"socket": "bazhen.sock"}'],
  ])("that ends well and answers %s has failed", (_what, said) => {
    expect(startedBy({ code: 0, answer: said, said: "" })).toEqual({
      kind: "failed",
      why: "It didn't say where Bazhen answers.",
    });
  });

  it("warns where the login shell gave no answer, but not of a Bazhen that ran before", () => {
    const failed = "it didn't answer within 10 s";
    const said = "warning: your login shell gave no environment\n";
    const warning = (already: boolean) =>
      startedBy({ code: 0, answer: answer({ failed, already }), said });
    expect([warning(false), warning(true)]).toEqual([
      { kind: "runs", socket: SOCKET, warning: said.trim() },
      { kind: "runs", socket: SOCKET, warning: null },
    ]);
  });

  it("is of a bazhen named by its whole path alone", async () => {
    expect(await started("bazhen", none).catch(String)).toBe("Error: bazhen isn't a whole path");
  });
});

/** A `bazhen` that answers a look with `said`. */
const finds = (said: string) => `[ "$*" = "find --login-env" ] && echo '${said}'`;

describe("a look for a Bazhen by the login shell", () => {
  it.each([
    [
      "one that is there",
      finds('{"shell": "/bin/zsh", "path": "/brew/bin", "bazhen": "/brew/bin/bazhen"}'),
      { bazhen: "/brew/bin/bazhen", path: "/brew/bin", isSilent: false },
    ],
    ["none", finds('{"path": "/bin"}'), { bazhen: null, path: "/bin", isSilent: false }],
    [
      "no whole path",
      finds('{"path": "/bin", "bazhen": "bazhen"}'),
      { bazhen: null, path: "/bin", isSilent: false },
    ],
    [
      "a shell that gave no answer",
      finds(`{"failed": "it did not answer within 10 s"}`),
      { bazhen: null, path: null, isSilent: true },
    ],
    ["nothing at all", "exit 1", { bazhen: null, path: null, isSilent: true }],
    ["no JSON", finds("bazhen"), { bazhen: null, path: null, isSilent: true }],
  ])("takes %s for what it is", async (_what, script, comes) => {
    expect(await found(bazhen(script))).toEqual(comes);
  });
});

describe("the app lives on", () => {
  it("when the program can't be started", async () => {
    const gone = await started(join(dir, "gone"), none);
    expect(gone).toMatchObject({
      kind: "failed",
      why: expect.stringMatching(/^It couldn't be started: .*ENOENT/),
    });
  });

  it("when what it hears the program by fails", async () => {
    const program = Object.assign(new EventEmitter(), {
      stdout: new PassThrough(),
      stderr: new PassThrough(),
    });
    const heard = heardOut(program, none);
    program.stdout.write("half");
    program.stdout.destroy(new Error("broken"));
    program.stderr.destroy(new Error("broken"));
    // The streams tell of it on the next turn.
    await new Promise((resolve) => setImmediate(resolve));
    program.emit("close", 1);
    expect(await heard).toMatchObject({ code: 1 });
  });

  it("when it ends while another still writes for it", async () => {
    const left = `(while echo more >&2; do sleep 0.05; done) & echo '${answer()}'`;
    expect(await started(bazhen(left), none)).toMatchObject({ kind: "runs", socket: SOCKET });
  });

  it("when more is said than anyone reads, of which it keeps the last", async () => {
    const long = "head -c 99999 /dev/zero | tr '\\0' a >&2; echo ' the reason' >&2; exit 1";
    const { why } = Object.assign({ why: "" }, await started(bazhen(long), none));
    expect([why.length < 20_000, why.endsWith("a the reason")]).toEqual([true, true]);
  });
});

describe("putting Bazhen here", () => {
  const FOLDER = "/home/ada/.local/share/bazhen-versions/0.1.0";
  const told = `echo '{"version":"0.1.0","folder":"${FOLDER}"}'`;

  it("gives the folder the program put itself in, with the command where that is wanted", async () => {
    const linked = bazhen(`[ "$*" = "install --json" ] && ${told}`);
    expect(await putHere(linked, true)).toBe(FOLDER);
    const alone = bazhen(`[ "$*" = "install --json --no-command" ] && ${told}`);
    expect(await putHere(alone, false)).toBe(FOLDER);
  });

  it("fails in the program's own words, whatever it answered", async () => {
    const failing = bazhen(`${told}; echo "the disk is full" >&2; exit 1`);
    await expect(putHere(failing, true)).rejects.toThrow(/^the disk is full$/);
    await expect(putHere(bazhen("echo hello"), true)).rejects.toThrow(/^It didn't say where/);
  });
});
