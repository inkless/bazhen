import { chmodSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { EventEmitter } from "node:events";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { PassThrough } from "node:stream";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  COMMAND,
  type Ended,
  type Forward,
  argumentsFor,
  call,
  callThrough,
  environmentFor,
  isDestination,
} from "./ssh.ts";

let dir = "";
beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), "bazhen-ssh-"));
});
afterEach(() => {
  rmSync(dir, { recursive: true, force: true });
});

/** Puts a script in ssh's place, and calls through it. */
function through(script: string, forward: Forward | null = null) {
  const program = join(dir, "ssh");
  writeFileSync(program, `#!/bin/sh\n${script}\n`);
  chmodSync(program, 0o700);
  return heard({ PATH: `${dir}:${process.env["PATH"] ?? ""}`, HOME: dir, BAZHEN_X: "1" }, forward);
}

/** A call with the environment `env`, and what was heard of it. */
function heard(env: NodeJS.ProcessEnv, forward: Forward | null = null) {
  const said: string[] = [];
  const all: Ended[] = [];
  const made = call(
    "me@mac",
    forward,
    {
      said: (bytes) => said.push(new TextDecoder().decode(bytes)),
      ended: (how) => all.push(how),
    },
    env,
  );
  return { made, said: () => said.join(""), all, ended: () => vi.waitFor(() => all[0] ?? fail()) };
}
const fail = () => expect.fail("the call hasn't ended");

describe("a call to another computer", () => {
  it("is ssh with its arguments, heard and answered until it is hung up", async () => {
    const forward = { socket: "/run/1", port: 7900 };
    const { made, said, all, ended } = through(
      `printf '%s\\n' "$@" > "$HOME/arguments"; env > "$HOME/env"; echo ready; cat; exit 7`,
      forward,
    );
    made.say("a line\n");
    await vi.waitFor(() => expect(said()).toBe("ready\na line\n"));
    made.hangUp();
    expect(await ended()).toEqual({ code: 7, complaint: "", isMissing: false });
    // Late words are nobody's, and break nothing.
    made.say("more\n");
    made.hangUp();
    expect(readFileSync(join(dir, "arguments"), "utf8")).toBe(
      `${argumentsFor("me@mac", forward).join("\n")}\n`,
    );
    expect(readFileSync(join(dir, "env"), "utf8")).not.toContain("BAZHEN_X");
    expect(all).toHaveLength(1);
  });

  it("hears nothing more once it is hung up, and ends though the other side never would", async () => {
    const { made, said, ended } = through("cat > /dev/null; exec head -c 4000000 /dev/zero");
    made.hangUp();
    await ended();
    expect(said()).toHaveLength(0);
  });

  it("tells what ssh complained of last, and no more than a few thousand letters of it", async () => {
    const { ended } = through(`head -c 9000 /dev/zero | tr '\\0' a >&2; echo denied >&2; exit 255`);
    const { code, complaint } = await ended();
    expect([code, complaint.length, complaint.endsWith("aaadenied\n")]).toEqual([255, 4_096, true]);
  });

  it("ends, and ends nothing else, where there is no ssh", async () => {
    const { made, all, ended } = heard({ PATH: dir, HOME: dir });
    made.say("a line\n");
    made.hangUp();
    expect(await ended()).toEqual({ code: null, complaint: "", isMissing: true });
    expect(all).toHaveLength(1);
  });

  it("outlives an ssh that is gone while it is spoken to", async () => {
    const { made, ended } = through("exec 0<&-; echo gone >&2; sleep 0.3; exit 1");
    const speaks = setInterval(() => made.say("a line\n".repeat(20_000)), 5);
    const { code } = await ended();
    clearInterval(speaks);
    expect(code).toBe(1);
  });

  it("hears each of its four ways to fail, before its end and after", () => {
    const streams = {
      stdin: new PassThrough(),
      stdout: new PassThrough(),
      stderr: new PassThrough(),
    };
    const ssh = Object.assign(new EventEmitter(), streams);
    const ends: Ended[] = [];
    callThrough(ssh, { said: () => undefined, ended: (how) => ends.push(how) });
    const missing = Object.assign(new Error("broken"), { code: "ENOENT" });
    const fails = () => {
      const all: EventEmitter[] = [ssh.stdin, ssh.stdout, ssh.stderr, ssh];
      for (const one of all) {
        expect(() => one.emit("error", missing)).not.toThrow();
      }
    };
    fails();
    ssh.emit("close", 0);
    fails();
    expect(ends).toEqual([{ code: null, complaint: "", isMissing: true }]);
  });

  it("says why where there is an ssh that can't be started, and there may be no streams", () => {
    const ssh = new EventEmitter();
    const ends: Ended[] = [];
    const made = callThrough(ssh, { said: () => undefined, ended: (how) => ends.push(how) });
    made.say("a line\n");
    made.hangUp();
    ssh.emit("error", Object.assign(new Error("spawn ssh EMFILE"), { code: "EMFILE" }));
    const complaint = "ssh couldn't be started: spawn ssh EMFILE";
    expect(ends).toEqual([{ code: null, complaint, isMissing: false }]);
  });

  it("ends with ssh, though a helper of ssh's holds on to its output", async () => {
    const { ended } = through("sleep 5 & echo bye >&2; exit 1");
    const before = performance.now();
    expect(await ended()).toMatchObject({ code: 1, complaint: "bye\n" });
    expect(performance.now() - before).toBeLessThan(4_500);
    // A run may leave no process behind.
    await new Promise((resolve) => setTimeout(resolve, 5_000));
  }, 15_000);
});

describe("what ssh is given", () => {
  it("asks nothing, lends nothing, leaves no master, and leads to the one port", () => {
    const options = [
      "IgnoreUnknown=*",
      "BatchMode=yes",
      "LogLevel=INFO",
      "StrictHostKeyChecking=yes",
      "ConnectTimeout=10",
      "ServerAliveInterval=5",
      "ServerAliveCountMax=2",
      "ForwardAgent=no",
      "ForwardX11=no",
      "Tunnel=no",
      "PermitLocalCommand=no",
      "RemoteCommand=none",
      "ControlMaster=no",
      "ControlPath=none",
      "ExitOnForwardFailure=no",
      "ClearAllForwardings=no",
      "SessionType=default",
      "StdinNull=no",
      "ForkAfterAuthentication=no",
    ].flatMap((option) => ["-o", option]);
    const leads = ["-L", "/run/1:127.0.0.1:7900"];
    const ends = ["--", "mac", COMMAND];
    expect(argumentsFor("mac", { socket: "/run/1", port: 7900 })).toEqual([
      "-T",
      ...options,
      ...leads,
      ...ends,
    ]);
    expect(argumentsFor("mac", null)).toEqual(["-T", ...options, ...ends]);
  });

  it.each([
    "mac",
    "me@mac",
    "10.0.0.5",
    "ssh://me@mac:2222",
    "ssh://[fe80::1]:22",
    "fe80::1%en0",
    "a_b-c.d",
  ])("may be %s", (destination) => {
    expect(isDestination(destination)).toBe(true);
  });

  it.each([
    "",
    "-oProxyCommand=true",
    "me@-oProxyCommand=true",
    "-l@mac",
    "ssh://-oProxyCommand=true",
    "mac;true",
    "mac true",
    "mac\n",
    "$(true)",
    "ssh://%2doX@mac",
    "ssh://a%60id%60@mac",
    "ssh://a%0Aid@mac",
    "ssh://a%24HOME@mac",
    "a%24HOME@mac",
    "a@b@c",
    "a/b",
    "m".repeat(256),
  ])("is never %j", (destination) => {
    expect(isDestination(destination)).toBe(false);
    expect(() => argumentsFor(destination, null)).toThrow("no computer");
  });

  it("is the app's environment without Bazhen's own", () => {
    const env = { PATH: "/bin", SSH_AUTH_SOCK: "/a", BAZHEN_TOKEN: "t", ELECTRON_RUN_AS_NODE: "1" };
    expect(environmentFor(env)).toEqual({
      PATH: "/bin",
      SSH_AUTH_SOCK: "/a",
      // Or the ssh to a jump host could ask in a window.
      SSH_ASKPASS_REQUIRE: "never",
    });
  });
});

/** Runs the command with `sh` as a login there would, bazhen on the paths named. */
const runs = (login: string, onPath: boolean) => {
  const bin = join(dir, "bin");
  const bazhen = `#!/bin/sh\necho "$0 $*"\n`;
  // The stand-in ssh runs the command as sshd does, by the person's own shell.
  writeFileSync(join(dir, ".profile"), login);
  writeFileSync(join(dir, "bazhen"), bazhen);
  chmodSync(join(dir, "bazhen"), 0o700);
  const path = onPath ? `${dir}:/usr/bin:/bin` : "/usr/bin:/bin";
  return {
    bin,
    ...through(`for last; do :; done; PATH=${path} SHELL=/bin/sh /bin/sh -c "$last"`),
  };
};

describe("the command there", () => {
  it("is found on the path of a command over ssh, and else on a login's", async () => {
    const plain = runs("", true);
    await plain.ended();
    const login = runs(`PATH=${dir}:$PATH`, false);
    await login.ended();
    expect([plain.said(), login.said()]).toEqual(
      Array.from({ length: 2 }, () => `${join(dir, "bazhen")} remote app\n`),
    );
  });

  it("ends as a shell that found nothing does", async () => {
    const none = runs("", false);
    expect(existsSync(none.bin)).toBe(false);
    expect((await none.ended()).code).toBe(127);
  });
});
