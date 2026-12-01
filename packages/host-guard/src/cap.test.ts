import { describe, expect, it } from "vitest";
import {
  CAPPED_ENV,
  CAPPED_MIN_SYSTEMD,
  cappedRunRefusal,
  cappedScope,
  fallbackWatchdog,
  isAncestor,
  judgeProbe,
  scopeArgv,
  sliceMemory,
  statParent,
  type ModeDeps,
  type Verdict,
} from "./cap.ts";
import { cgroupOf } from "./scope.ts";

const GIB = 1024 ** 3;

const cap = { memory: 8 * GIB, timeMs: 20 * 60_000 };
const SCOPE =
  "/user.slice/user-1000.slice/user@1000.service/bazhen.slice/bazhen-tests.slice/" +
  "bazhen-capped-42-1.scope";

const reader =
  (files: Record<string, string>) =>
  (path: string): string | undefined =>
    files[path];

const yes = () => true;
const ok: Verdict = { ok: true };
const no: Verdict = { ok: false, why: "systemd-run is missing" };
/** A probe that throws, so a mode that needs none is seen to make none. */
const deps = (over: Partial<ModeDeps>): ModeDeps => ({
  inScope: () => false,
  watchdog: () => undefined,
  probe: () => Promise.reject(new Error("probed")),
  ...over,
});

describe("the caps", () => {
  it("holds every run together below the whole machine, in whole pages", () => {
    expect(sliceMemory(10 * GIB)).toBe(6 * GIB);
    // Whole MiB, a multiple of any page size, so the cap reads back from the kernel as it was set.
    expect(sliceMemory(10 * GIB + 12_345) % 1024 ** 2).toBe(0);
  });

  it("asks systemd to kill only the biggest process, without swap, and to forget a failed scope", () => {
    const argv = scopeArgv("u.scope", cap, "vitest", ["run"]);
    expect(argv).toEqual(
      expect.arrayContaining([
        "--slice=bazhen-tests.slice",
        `MemoryMax=${8 * GIB}`,
        "MemorySwapMax=0",
        "OOMPolicy=continue",
        "RuntimeMaxSec=1200",
        "CollectMode=inactive-or-failed",
        "--expand-environment=no",
      ]),
    );
    expect(argv.slice(-3)).toEqual(["--", "vitest", "run"]);
  });

  it("leaves a command's dollar signs to the command, telling systemd so once", () => {
    const argv = scopeArgv("u.scope", cap, "sh", ["-c", "echo ${x}"]);
    const named = argv.filter((a) => a.startsWith("--expand-environment"));
    expect([named, argv.indexOf("--expand-environment=no") < argv.indexOf("--")]).toEqual([
      ["--expand-environment=no"],
      true,
    ]);
  });
});

describe("whether this process is in a capped run", () => {
  it("reads the cgroup's own cap", () => {
    const read = reader({
      "/proc/self/cgroup": `0::${SCOPE}\n`,
      [`/sys/fs/cgroup${SCOPE}/memory.max`]: "8589934592\n",
    });
    expect(cappedScope(read)).toBe(8 * GIB);
  });

  it("isn't fooled by a scope of that name with no memory cap", () => {
    const read = reader({
      "/proc/self/cgroup": `0::${SCOPE}\n`,
      [`/sys/fs/cgroup${SCOPE}/memory.max`]: "max\n",
    });
    expect(cappedScope(read)).toBeUndefined();
  });

  it("isn't fooled by a capped cgroup outside the slice", () => {
    const elsewhere = SCOPE.replace("bazhen-tests.slice", "app.slice");
    const read = reader({
      "/proc/self/cgroup": `0::${elsewhere}\n`,
      [`/sys/fs/cgroup${elsewhere}/memory.max`]: "8589934592\n",
    });
    expect(cappedScope(read)).toBeUndefined();
  });

  it("reads the unified hierarchy's line among v1 ones", () => {
    expect(cgroupOf("12:pids:/x\n0::/a/b.scope\n")).toBe("/a/b.scope");
  });

  it("trusts a watched run's variable only while its watchdog lives, as an ancestor", () => {
    const env = { [CAPPED_ENV]: "fallback:4242" };
    expect(fallbackWatchdog(env, yes, yes)).toBe(4242);
    expect(fallbackWatchdog(env, () => false, yes)).toBeUndefined();
    expect(fallbackWatchdog(env, yes, () => false)).toBeUndefined();
    expect(fallbackWatchdog({ [CAPPED_ENV]: "systemd:4242" }, yes, yes)).toBeUndefined();
  });

  it("finds an ancestor by walking parent pids, and stops at init or a loop", () => {
    const parents: Record<number, number> = { 50: 40, 40: 30, 30: 1, 60: 61, 61: 60 };
    const parent = (pid: number) => parents[pid];
    expect([30, 40].map((pid) => isAncestor(pid, parent, 50))).toEqual([true, true]);
    expect([50, 1, 99].map((pid) => isAncestor(pid, parent, 50))).toEqual([false, false, false]);
    expect(isAncestor(99, parent, 60)).toBe(false);
  });
});

describe("the probe's verdict", () => {
  const slice = 37 * GIB;
  const good = {
    version: CAPPED_MIN_SYSTEMD,
    memory: `${cap.memory}\n`,
    swap: "0\n",
    slice: `${slice}\n`,
    sliceSwap: "0\n",
  };

  it("takes a scope that reads back every cap it was given", () => {
    expect(judgeProbe(cap, slice, good)).toEqual({ ok: true });
  });

  it("refuses a memory controller that took MemoryMax and enforces nothing", () => {
    expect(judgeProbe(cap, slice, { ...good, memory: "max\n" })).toMatchObject({
      ok: false,
      why: expect.stringContaining("memory.max reads max"),
    });
  });

  it("refuses a scope that can still swap, or a slice without its cap", () => {
    expect(judgeProbe(cap, slice, { ...good, swap: "max" })).toMatchObject({ ok: false });
    expect(judgeProbe(cap, slice, { ...good, slice: "max" })).toMatchObject({ ok: false });
    expect(judgeProbe(cap, slice, { ...good, sliceSwap: "max" })).toMatchObject({ ok: false });
  });

  it("refuses a systemd whose scopes can't take OOMPolicy", () => {
    expect(judgeProbe(cap, slice, { ...good, version: CAPPED_MIN_SYSTEMD - 1 })).toMatchObject({
      ok: false,
      why: expect.stringContaining(`older than ${CAPPED_MIN_SYSTEMD}`),
    });
  });
});

describe("whether vitest may start", () => {
  it("starts inside a capped scope without asking systemd", async () => {
    await expect(cappedRunRefusal({}, deps({ inScope: () => true }))).resolves.toBeUndefined();
  });

  it("refuses to start outside any capped run", async () => {
    await expect(cappedRunRefusal({}, deps({}))).resolves.toBe("it isn't inside a capped run");
  });

  it("takes a watched run only where systemd can't cap, so the variable is no way round it", async () => {
    const watched = { watchdog: () => 7 };
    await expect(
      cappedRunRefusal({}, deps({ ...watched, probe: async () => no })),
    ).resolves.toBeUndefined();
    await expect(
      cappedRunRefusal({}, deps({ ...watched, probe: async () => ok })),
    ).resolves.toContain("systemd can cap a run here");
  });
});

describe("reading /proc", () => {
  it("reads a parent pid past a command name that has spaces and parens in it", () => {
    expect(statParent("4242 (a (b) c) S 77 4242 4242 0 -1")).toBe(77);
  });
});
