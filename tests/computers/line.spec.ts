// The desktop app's line to another computer, with the person's own ssh and a real Bazhen there,
// which tests/computers/other.sh made. Run by `make test-real ARGS=computers`.

import { execFileSync, spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import {
  type Dirent,
  chmodSync,
  existsSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { type Server, type Socket, connect, createServer } from "node:net";
import { hostname, tmpdir } from "node:os";
import { join } from "node:path";
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { openDoor } from "../../apps/electron/src/remote/door.ts";
import { type State, greetingOf, lineTo } from "../../apps/electron/src/remote/line.ts";
import { COMMAND } from "../../apps/electron/src/remote/ssh.ts";
import { openWorld } from "../../apps/electron/src/remote/world.ts";
import { VERSION } from "../../apps/electron/src/version.ts";

const DISPOSABLE = "/etc/bazhen-disposable-host";
const given = process.env["BZ_OTHER_SSH_CONFIG"];
if (!existsSync(DISPOSABLE) || given === undefined) {
  throw new Error("There is no other computer here: run make test-real ARGS=computers.");
}
const SSH_CONFIG = readFileSync(given, "utf8");
/** The lines of the host `other`, past its name. */
const OTHER = /^Host other\n((?: .*\n)+)/m.exec(SSH_CONFIG)?.[1] ?? "";
const SSHD_PORT = Number(/^ *Port (\d+)$/m.exec(OTHER)?.[1]);

const SOON = { timeout: 30_000, interval: 100 };
/** Runs `line` in the other computer's shell. */
const there = (line: string) =>
  execFileSync("ssh", ["-F", given, "other", line], { encoding: "utf8" });

let dir = "";
const pathBefore = process.env["PATH"] ?? "";
const ends: (() => void)[] = [];
beforeAll(() => {
  there("bazhen stop; bazhen start");
});
afterAll(() => {
  there("bazhen stop");
});
beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), "bazhen-line-"));
});
afterEach(() => {
  for (const end of ends.splice(0).toReversed()) end();
  process.env["PATH"] = pathBefore;
  rmSync(dir, { recursive: true, force: true });
});

/** Has the person's ssh configuration be `hosts`, for an `ssh` found before the system's. */
function configured(hosts: string) {
  writeFileSync(join(dir, "config"), hosts, { mode: 0o600 });
  writeFileSync(join(dir, "ssh"), `#!/bin/sh\nexec /usr/bin/ssh -F "${dir}/config" "$@"\n`);
  chmodSync(join(dir, "ssh"), 0o700);
  process.env["PATH"] = `${dir}:${pathBefore}`;
}

/** The app's own part: the line to `destination`, and the door its page would come by. */
async function lined(destination: string, port = 7_911) {
  const world = openWorld(undefined);
  ends.push(world.close);
  const door = await openDoor(null);
  ends.push(door.close);
  const found = await greetingOf(destination, world);
  if (!("greeting" in found)) throw new Error(found.why);
  const { daemonId } = found.greeting;
  const states: State[] = [];
  const appId = crypto.randomUUID().replaceAll("-", "");
  const line = lineTo(
    { destination, daemonId, port, appId, name: destination },
    () => "PC",
    world,
    {
      stands: (state) => states.push(state),
      leads: door.leadTo,
      greeted: () => undefined,
    },
  );
  ends.push(() => line.close());
  line.show(true);
  line.call();
  const status = async (pass: string | null) => {
    const headers = pass === null ? {} : { authorization: `Bearer ${pass}` };
    const answer = await fetch(`http://127.0.0.1:${door.port}/v1/state`, { headers });
    await answer.arrayBuffer();
    return answer.status;
  };
  return {
    line,
    states,
    status,
    name: found.greeting.name,
    isUp: () => vi.waitFor(() => expect(states.at(-1)).toEqual({ kind: "up" }), SOON),
  };
}

/** What the file at `path` holds; nothing for another's, or a process that has just ended. */
const readable = (path: string) => {
  try {
    return readFileSync(path, "utf8");
  } catch {
    return "";
  }
};

/** Every file under `folder`, but those in a folder of another's. */
function filesIn(folder: string): string[] {
  let entries: Dirent[] = [];
  try {
    entries = readdirSync(folder, { withFileTypes: true });
  } catch {
    // Another's, which this person's programs write nothing in.
  }
  return entries.flatMap((entry) => {
    const path = join(folder, entry.name);
    if (entry.isDirectory()) return filesIn(path);
    return entry.isFile() ? [path] : [];
  });
}

/** The processes here of ssh to `destination`. */
const sshTo = (destination: string) =>
  readdirSync("/proc").filter((pid) => {
    const words = readable(`/proc/${pid}/cmdline`).split("\0");
    return /(?:^|\/)ssh$/.test(words[0] ?? "") && words.includes(destination);
  });

/** What carries bytes to the other computer's sshd until it goes dead, as a network may. */
async function network() {
  const sockets: Socket[] = [];
  let isDead = false;
  const server: Server = createServer((comes) => {
    const leads = connect(SSHD_PORT, "127.0.0.1");
    sockets.push(comes, leads);
    for (const [one, other] of [
      [comes, leads],
      [leads, comes],
    ] as const) {
      one.on("error", () => undefined);
      one.on("data", (bytes: Buffer) => {
        if (!isDead) other.write(bytes);
      });
      one.on("close", () => {
        if (!isDead) other.destroy();
      });
    }
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  ends.push(() => {
    server.close();
    for (const socket of sockets) socket.destroy();
  });
  const address = server.address();
  const port = typeof address === "object" ? address?.port : undefined;
  const host = OTHER.replace(
    /^( *)Port \d+$/m,
    `$1Port ${port}\n$1HostKeyAlias [127.0.0.1]:${SSHD_PORT}`,
  );
  configured(`Host far\n${host}`);
  return {
    dies() {
      isDead = true;
    },
    heals() {
      isDead = false;
    },
  };
}

describe("the line to a real Bazhen", () => {
  it("lets the app in by its passes alone, and again after a restart there", async () => {
    configured(SSH_CONFIG);
    const { line, status, isUp } = await lined("other");
    await isUp();
    const first = line.pass();
    expect([await status(null), await status(first)]).toEqual([401, 200]);

    const named = await fetch("http://127.0.0.1:7911/v1/computer/name", {
      method: "POST",
      headers: { authorization: `Bearer ${first}`, "content-type": "application/json" },
      body: JSON.stringify({ name: "Mac" }),
    });
    expect([named.status, (await lined("other")).name]).toEqual([204, "Mac"]);

    there("bazhen stop; bazhen start");
    await vi.waitFor(() => expect(line.pass()).not.toBe(first), SOON);
    expect([await status(first), await status(line.pass())]).toEqual([401, 200]);
  });

  it("finds the port its page has now", async () => {
    configured(SSH_CONFIG);
    const { line, status, isUp } = await lined("other", 7_999);
    await isUp();
    expect(await status(line.pass())).toBe(200);
  });

  it("stands though a forward of the person's own finds its port taken", async () => {
    const taken = await openDoor(null);
    ends.push(taken.close);
    const own = `  LocalForward 127.0.0.1:${taken.port} 127.0.0.1:7911\n`;
    configured(`Host other\n${OTHER}${own}`);
    const { line, status, isUp, states } = await lined("other");
    await isUp();
    expect(await status(line.pass())).toBe(200);
    expect(states.map(({ kind }) => kind)).toEqual(["connecting", "up"]);
  });

  it("stands though the config for that host is one that only forwards", async () => {
    const only = [
      "ClearAllForwardings yes",
      "SessionType none",
      "StdinNull yes",
      "ForkAfterAuthentication yes",
      "IgnoreUnknown UseKeychain",
      "UseKeychain yes",
    ];
    configured(`Host other\n${OTHER}${only.map((line) => `  ${line}\n`).join("")}`);
    const { line, status, isUp } = await lined("other");
    await isUp();
    expect(await status(line.pass())).toBe(200);
  });

  it("makes no second call while the first doesn't end there, and calls once it has", async () => {
    const key = join(dir, "stuck");
    execFileSync("ssh-keygen", ["-q", "-t", "ed25519", "-N", "", "-C", "stuck", "-f", key]);
    // A login that hangs the first time: it says nothing, and doesn't end with its input.
    const held = `command="mkdir ~/.stuck && exec sleep 55" ${readFileSync(`${key}.pub`, "utf8").trim()}`;
    there(`echo '${held}' >> ~/.ssh/authorized_keys`);
    configured(`Host stuck\n${OTHER.replace(/IdentityFile .*/, `IdentityFile ${key}`)}`);
    const world = openWorld(undefined);
    ends.push(world.close);
    const states: State[] = [];
    let calls = 0;
    const line = lineTo(
      { destination: "stuck", daemonId: "", port: 7_911, appId: "", name: "Mac" },
      () => "PC",
      {
        ...world,
        call: (...how) => {
          calls += 1;
          return world.call(...how);
        },
      },
      { stands: (state) => states.push(state), leads: () => undefined, greeted: () => undefined },
    );
    ends.push(() => line.close());
    line.show(true);
    line.call();
    const why = "The last ssh to Mac hasn't ended. Once it has, Mac is called again.";
    await vi.waitFor(() => expect(states.at(-1)).toEqual({ kind: "away", why }), {
      timeout: 50_000,
      interval: 100,
    });
    expect([calls, sshTo("stuck").length]).toEqual([1, 1]);
    await vi.waitFor(() => expect(calls).toBe(2), SOON);
    line.close();
    await vi.waitFor(() => expect(sshTo("stuck")).toEqual([]), SOON);
  });

  it("tells in words that a key is held to one command", async () => {
    configured(SSH_CONFIG);
    const world = openWorld(undefined);
    ends.push(world.close);
    expect(await greetingOf("other-held", world)).toEqual({
      // It is refused before the daemon is asked, which alone knows the name the person gave.
      why: expect.stringContaining(`held to one command on ${hostname()}`),
    });
  });

  it.each([
    ["a key it doesn't take", /IdentityFile .*/, "IdentityFile /dev/null", "Permission denied ("],
    [
      "a computer nobody said yes to",
      /UserKnownHostsFile .*/,
      "UserKnownHostsFile /dev/null",
      "Host key verification failed",
    ],
  ])("says why it isn't let in with %s, though the config keeps ssh quiet", async (...of) => {
    const [, line, instead, why] = of;
    const host = OTHER.replace(line, instead);
    expect(host).not.toBe(OTHER);
    configured(`Host quiet\n${host}  LogLevel QUIET\n`);
    const world = openWorld(undefined);
    ends.push(world.close);
    expect(await greetingOf("quiet", world)).toEqual({ why: expect.stringContaining(why) });
  });

  it("says that ssh finds an old bazhen there, where the one that runs is two versions newer", async () => {
    there("bazhen stop");
    // Stands in for the newer one, on the daemon's socket, until its input ends.
    const script = `
      const { mkdirSync, rmSync } = require("node:fs");
      const run = "/tmp/bazhen-" + process.getuid();
      const health = ${JSON.stringify({
        status: "ok",
        appVersion: "9.0.0",
        protocolId: "p",
        v: VERSION + 2,
        runtimes: [],
        page: "http://127.0.0.1:7911",
        daemonId: "host_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d",
      })};
      mkdirSync(run, { recursive: true, mode: 0o700 });
      rmSync(run + "/bazhen.sock", { force: true });
      require("node:http")
        .createServer((_asked, answer) => answer.end(JSON.stringify(health)))
        .listen(run + "/bazhen.sock", () => console.log("it answers"));
      process.stdin.resume().on("end", () => {
        rmSync(run + "/bazhen.sock", { force: true });
        process.exit();
      });`;
    const newer = spawn("ssh", ["-F", given, "other", `node -e '${script}'`], {
      stdio: ["pipe", "pipe", "inherit"],
    });
    const ended = once(newer, "exit");
    try {
      let said = "";
      newer.stdout.on("data", (bytes: Buffer) => {
        said += bytes.toString();
      });
      await vi.waitFor(() => expect(said).toContain("it answers"), SOON);
      configured(SSH_CONFIG);
      const world = openWorld(undefined);
      ends.push(world.close);
      expect(await greetingOf("other", world)).toEqual({
        why: `The bazhen that ssh finds on ${hostname()} is older than the Bazhen that runs there. Update it, or have ssh find the newer one.`,
      });
    } finally {
      newer.stdin.end();
      await ended;
      there("bazhen start");
    }
  });

  it("says that its key may open no connection there, and leads nowhere", async () => {
    const key = join(dir, "narrow");
    execFileSync("ssh-keygen", ["-q", "-t", "ed25519", "-N", "", "-C", "narrow", "-f", key]);
    const held = `no-port-forwarding ${readFileSync(`${key}.pub`, "utf8").trim()}`;
    there(`echo '${held}' >> ~/.ssh/authorized_keys`);
    configured(`Host narrow\n${OTHER.replace(/IdentityFile .*/, `IdentityFile ${key}`)}`);
    const { states } = await lined("narrow");
    await vi.waitFor(
      () =>
        expect(states.at(-1)).toEqual({
          kind: "away",
          why: "ssh to narrow works, but it lets no connection through to Bazhen there.",
        }),
      SOON,
    );
  });

  it("keeps its pass out of every file it makes and every program's arguments", async () => {
    configured(SSH_CONFIG);
    const { line, isUp } = await lined("other");
    await isUp();
    const pass = String(line.pass());
    expect(pass.length).toBeGreaterThan(20);
    const files = filesIn(tmpdir());
    const told = readdirSync("/proc")
      .filter((name) => /^\d+$/.test(name))
      .flatMap((pid) => [`/proc/${pid}/cmdline`, `/proc/${pid}/environ`]);
    // What it looks through holds what it should: ssh's own arguments.
    expect(told.some((path) => readable(path).includes("bazhen remote app"))).toBe(true);
    expect(files).toContain(join(dir, "config"));
    expect([...files, ...told].filter((path) => readable(path).includes(pass))).toEqual([]);
  });

  it("tells what ssh says of a host it has never seen", async () => {
    configured(
      `Host new\n${OTHER.replace(/UserKnownHostsFile .*/, "UserKnownHostsFile /dev/null")}`,
    );
    const world = openWorld(undefined);
    ends.push(world.close);
    expect(await greetingOf("new", world)).toEqual({ why: "Host key verification failed." });
  });

  it("comes back over a new call once the network was dead", async () => {
    const net = await network();
    const { line, status, isUp, states } = await lined("far");
    await isUp();
    net.dies();
    await vi.waitFor(() => expect(states.at(-1)?.kind).not.toBe("up"), SOON);
    net.heals();
    await isUp();
    expect(await status(line.pass())).toBe(200);
  });
});

describe("ssh, on a network that went dead", () => {
  it("ends by itself once it is hung up, well within half a minute", async () => {
    const net = await network();
    const { line, isUp } = await lined("far");
    await isUp();
    expect(sshTo("far").length).toBeGreaterThan(0);
    net.dies();
    line.close();
    const before = performance.now();
    await vi.waitFor(() => expect(sshTo("far")).toEqual([]), SOON);
    expect(performance.now() - before).toBeLessThan(20_000);
  });

  it("is left no longer by an app that ended beside it", async () => {
    const net = await network();
    const ssh = new URL("../../apps/electron/src/remote/ssh.ts", import.meta.url).href;
    // An app that calls, and ends as it is greeted.
    const app =
      `const { call } = await import(${JSON.stringify(ssh)});` +
      `call("far", null, { said: (b) => String(Buffer.from(b)).includes("greeting") && process.exit(3), ended: () => process.exit(4) });`;
    const ended = await new Promise<number | null>((resolve) => {
      spawn(process.execPath, ["--input-type=module", "-e", app], { stdio: "ignore" }).on(
        "exit",
        (code) => {
          net.dies();
          resolve(code);
        },
      );
    });
    expect(ended).toBe(3);
    const before = performance.now();
    await vi.waitFor(() => expect(sshTo("far")).toEqual([]), SOON);
    expect(performance.now() - before).toBeLessThan(20_000);
  });
});

/** Runs the command as sshd does, by `shell`, for a person whose login finds `bazhen` or doesn't. */
const runs = (shell: string, finds: boolean) => {
  const bin = join(dir, "bin");
  execFileSync("mkdir", ["-p", bin, join(dir, "fish")]);
  writeFileSync(join(bin, "bazhen"), `#!/bin/sh\necho "found: $*"; cat\n`, { mode: 0o755 });
  const adds = finds ? `PATH="${bin}:$PATH"; export PATH\n` : "";
  for (const file of [".profile", ".bash_profile", ".zprofile"]) {
    writeFileSync(join(dir, file), `echo Welcome\n${adds}`);
  }
  writeFileSync(
    join(dir, "fish", "config.fish"),
    `status is-login; and echo Welcome\n${finds ? `status is-login; and set -gx PATH ${bin} $PATH\n` : ""}`,
  );
  const env = { HOME: dir, XDG_CONFIG_HOME: dir, SHELL: shell, PATH: "/usr/bin:/bin" };
  const ran = spawnSync(shell, ["-c", COMMAND], { env, input: "a line\n", encoding: "utf8" });
  return { code: ran.status, said: ran.stdout };
};

describe("the command, as each shell runs it", () => {
  const SHELLS = ["/bin/sh", "/bin/bash", "/usr/bin/zsh", "/usr/bin/fish"];
  it.each(SHELLS)("%s finds bazhen where only a login does, and hands on the input", (shell) => {
    expect(runs(shell, true)).toEqual({ code: 0, said: "Welcome\nfound: remote app\na line\n" });
  });

  it.each(SHELLS)("%s says so by its code where there is no bazhen", (shell) => {
    expect(runs(shell, false)).toEqual({ code: 127, said: "Welcome\n" });
  });
});
