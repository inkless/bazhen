import { describe, expect, it } from "vitest";
import {
  allowedSignalFailures,
  chokepointReaches,
  isSignallingSource,
  isSignallingTest,
  rawSignalCalls,
} from "./signal-paths.ts";

const calls = (file: string, text: string) => rawSignalCalls(file, text).map((c) => c.call);

describe("raw signal calls in Rust", () => {
  it("finds each way of sending one, imports and aliases included", () => {
    const source = [
      "use rustix::process::{kill_process as k, kill_process_group};",
      "rustix::process::kill_current_process_group(Signal::KILL);",
      "rustix::process::pidfd_send_signal(&fd, Signal::KILL);",
      "unsafe { libc::kill(pid, libc::SIGKILL) };",
      "unsafe { libc::killpg(pgid, libc::SIGKILL) };",
      "nix::sys::signal::kill(pid, None);",
      "unsafe { libc::tgkill(tgid, tid, libc::SIGKILL) };",
      "unsafe { libc::syscall(libc::SYS_tkill, tid, 9) };",
      "unsafe { nix::libc::r#kill(pid, 9) };",
    ].join("\n");
    expect(calls("a.rs", source)).toEqual([
      "kill_process",
      "kill_process_group",
      "kill_current_process_group",
      "pidfd_send_signal",
      "libc::kill",
      "killpg",
      "signal::kill",
      "tgkill",
      "SYS_tkill",
      "libc::r#kill",
    ]);
  });

  it("finds an import of a kill, a glob or a rename from libc or a signal module, however nested", () => {
    const source = [
      "use libc::*;",
      "use std::io::*;",
      "use nix::{sys::signal::{kill, Signal}, unistd::Pid};",
      "use nix::unistd::*;",
      "use nix::sys::{signal::*, wait::*};",
      "use rustix::process as p;",
      "use nix::{sys::signal::*};",
      "use libc_print::*;",
      "use nix::{",
      "    sys::{signal::{self as s}, wait},",
      "};",
      "use libc::{c_int, pid_t};",
      "use nix::libc as c;",
      "use nix::sys::signal::{Signal, SigSet};",
      "use nix::libc::*;",
      "use tokio::signal::unix::{signal, SignalKind};",
      "use crate::a::signal::*;",
      "use nix::sys::{signal::{r#kill}};",
      "extern crate libc as c2;",
      "use tokio::signal as ts;",
    ].join("\n");
    expect(rawSignalCalls("a.rs", source).map((c) => c.line)).toEqual([
      1, 3, 5, 7, 9, 13, 15, 17, 18, 19, 20,
    ]);
  });

  it("finds a re-export of libc or a signal module, which another file could import from", () => {
    const source = [
      "pub use nix::sys::signal;",
      "pub(crate) use libc;",
      "pub(in crate::a) use nix::sys::signal::Signal;",
      "pub use std::io;",
      "use nix::sys::signal;",
    ].join("\n");
    expect(rawSignalCalls("a.rs", source).map((c) => c.line)).toEqual([1, 2, 3]);
  });
});

describe("chokepointReaches", () => {
  it("finds each glob use and each kill named other than as a method, by line", () => {
    const source = [
      "use super::*;",
      "use crate::{a::{b, *}, c};",
      "use std::process::Command;",
      "kill(p, 9);",
      "super::kill(p, 9);",
      "let k = r#kill;",
      "child.kill();",
      "child . r#kill();",
      "// kill(p, 9)",
      '"kill(p, 9)";',
      "let killed = kill_switch;",
      "test_kill_process(p);",
      "Signal::KILL;",
    ].join("\n");
    expect(chokepointReaches(source)).toEqual([
      { line: 1, call: "use super::*" },
      { line: 2, call: "use crate::{a::{b, *}, c}" },
      { line: 4, call: "a bare `kill`" },
      { line: 5, call: "a bare `kill`" },
      { line: 6, call: "a bare `kill`" },
    ]);
  });
});

describe("raw signal calls in TypeScript", () => {
  it("reads an alias, a division and a start's arguments after a long stretch of object keys", () => {
    const keys = Array.from({ length: 20_000 }, (_, i) => `  k${i}: v${i},`);
    const source = [
      "const o = {",
      ...keys,
      "};",
      "const p: NodeJS.Process = process;",
      "p.abort();",
      "n = a! / b; child.kill(); m = c / d;",
    ].join("\n");
    expect(rawSignalCalls("a.ts", source).map((c) => c.line)).toEqual([20_004, 20_005]);
  });
});

const loaded = (line: number) => ({
  line,
  call: "child_process named outside an import",
  unfollowed: true,
});

describe("starts the scan can't follow to a call", () => {
  const imports = [
    'import { execFile, spawn as sp } from "node:child_process";',
    'import cp, { fork } from "child_process";',
    'import * as ns from "node:child_process";',
    'import { promisify } from "node:util";',
    "const run = promisify(execFile);",
  ];

  it("lets the checks' start list name child_process as data where it's allowed, and nowhere else", () => {
    const list = "scripts/child-process.ts";
    const names =
      'export const CHILD_PROCESS_MODULES = ["child_process", "node:child_process"] as const;';
    expect(rawSignalCalls(list, names)).toEqual([]);
    expect(allowedSignalFailures(list, names)).toEqual([]);
    expect(isSignallingSource(list, names)).toBe(false);
    expect(rawSignalCalls(list, `${names}\nconst m = require("child_process");`)).toEqual([
      loaded(2),
    ]);
    expect(rawSignalCalls("a.ts", names)).toEqual([loaded(1), loaded(1)]);
  });

  it("counts an unfollowed start, or child_process loaded, as a signalling source", () => {
    expect(isSignallingSource("a.ts", `${imports[0]}\nconst ef = execFile;`)).toBe(true);
    expect(isSignallingSource("a.ts", 'const cp = require("child_process");')).toBe(true);
    expect(isSignallingSource("a.ts", `${imports[0]}\nexecFile("ls", ["-A"]);`)).toBe(false);
  });
});

describe("kills by a process started to send them", () => {
  it("counts a whole-file entry once, so its own count holds", () => {
    expect(allowedSignalFailures("scripts/signal-paths.test.ts", "const a = 1;\n")).toEqual([]);
  });

  it("allows capped its wrapper and four systemctl calls on its own unit, and no fifth or other", () => {
    const run = "crates/bazhen-capped/src/run.rs";
    const own = [
      "fn systemctl(args: &[&str], limit: Duration) -> Result<Option<String>, RunError> {",
      '    let args: Vec<String> = ["--user"].iter().chain(args).map(|a| (*a).to_owned()).collect();',
      '    Ok(output("systemctl", &args, limit)?)',
      "}",
      'systemctl(&["kill", "--signal=SIGKILL", unit], STEP_TIMEOUT)?;',
      'systemctl(&["kill", &format!("--signal={name}"), unit], STEP_TIMEOUT)?;',
      'let _ = systemctl(&["stop", &unit], STOP_GRACE + STEP_TIMEOUT);',
      'systemctl(&["stop", &unit], STOP_GRACE + STEP_TIMEOUT)?;',
    ].join("\n");
    expect([calls(run, own), allowedSignalFailures(run, own)]).toEqual([[], []]);
    const fifth = `${own}\nsystemctl(&["stop", &unit], STEP_TIMEOUT)?;`;
    expect(allowedSignalFailures(run, fifth)).toEqual([
      expect.stringMatching(/run\.rs: an allowed signal .* is found 5 times, not 4/),
    ]);
    const other = `${own}\nsystemctl(&["stop", &other], STEP_TIMEOUT)?;`;
    expect(calls(run, other)).toEqual(["systemctl kill"]);
  });

  it("allows host-guard's cap no systemctl kill or stop, since it runs no scope of its own", () => {
    const cap = "packages/host-guard/src/cap.ts";
    const kill = 'output("systemctl", ["--user", "kill", `--signal=${signal}`, unit]);';
    const stop = 'output("systemctl", ["--user", "stop", unit], STOP_GRACE_MS + STEP_TIMEOUT_MS);';
    expect([calls(cap, kill), calls(cap, stop)]).toEqual([["systemctl kill"], ["systemctl kill"]]);
    expect(calls(cap, "process.kill(pid);")).toEqual(["process.kill"]);
  });

  it("finds Rust's kill by a use group or a raw syscall", () => {
    expect(
      calls(
        "a.rs",
        "use nix::sys::signal::{kill, Signal};\nuse libc::{getpid, kill};\nlibc::syscall(libc::SYS_kill, p, 9);\nlibc::sigqueue(p, 9, v);",
      ),
    ).toEqual([
      "use nix::sys::signal::{kill, Signal}",
      "use libc::{getpid, kill}",
      "SYS_kill",
      "sigqueue",
    ]);
  });
});

describe("signalling sources", () => {
  it("counts a chokepoint, a raw call and a call through a chokepoint", () => {
    expect(isSignallingSource("packages/host-guard/src/signal.ts", "")).toBe(true);
    expect(isSignallingSource("a.rs", "kill_process(p, s);")).toBe(true);
    expect(isSignallingSource("a.ts", "signalGroup(child, 'SIGTERM');")).toBe(true);
    expect(isSignallingSource("a.ts", "rebindHolder(proof);")).toBe(true);
    expect(isSignallingSource("a.ts", "signalOwnChild(child, 'SIGINT');")).toBe(true);
    const scope = 'execFile(file, args, { env, timeout, encoding: "utf8" }, done);';
    expect(rawSignalCalls("packages/host-guard/src/scope.ts", scope)).toEqual([]);
    expect(isSignallingSource("packages/host-guard/src/scope.ts", scope)).toBe(true);
    expect(isSignallingSource("scripts/signal-paths.test.ts", 'const s = "kill -9 -1";')).toBe(
      false,
    );
    expect(isSignallingSource("a.ts", "await rebindHolderSocket(holder);")).toBe(true);
    expect(
      ["startHolderWith", "rebindHolderWith", "killHolderAt", "rebindHolderAt"].filter(
        (name) => !isSignallingSource("a.ts", `${name}(x);`),
      ),
    ).toEqual([]);
    // Its never-ready path kills, so a caller of it is changed only in a sandbox too.
    expect(isSignallingSource("a.ts", "await startHolder({ binary, root, spec, env });")).toBe(
      true,
    );
    expect(isSignallingSource("a.rs", "bazhen_test_signal::signal(pid, Signal::USR1)?;")).toBe(
      true,
    );
    expect(isSignallingSource("a.rs", "self.child.close(self.pty.foreground_group(), now);")).toBe(
      true,
    );
    expect(isSignallingSource("a.rs", "use crate::child::{ChildProcess, Reaper};")).toBe(true);
    expect(isSignallingSource("a.rs", "bazhen_host_guard::kill_holder(&proof)?;")).toBe(true);
    expect(isSignallingSource("a.rs", "if let Some(at) = self.child.close_step(now) {}")).toBe(
      true,
    );
  });

  it("counts the holder client's requests to signal, close or respawn, and not a hang-up", () => {
    const requests = [
      "async signal(signal: HolderSignal, options?: RequestOptions): Promise<void> {",
      "async respawn(spec: HolderProcessSpec, options?: RequestOptions): Promise<void> {",
      "async close(options?: RequestOptions): Promise<void> {",
    ];
    const others = [
      "async close(): Promise<void> {",
      "void reset().finally(() => connection.hangUp());",
      "await client.paste(paste, options);",
    ];
    expect([
      requests.filter((code) => !isSignallingSource("a.ts", code)),
      others.filter((code) => isSignallingSource("a.ts", code)),
    ]).toEqual([[], []]);
  });

  it("counts what starts or drives a session's end in the holder, and not the engine's Ending", () => {
    const sources = [
      "let session = Session::led_by(pid)?;",
      "self.ending = Some(Ending::start(session, now));",
      "Ok(pids) => self.pass_among(pids, signal),",
      "guard::signal_member(pid, session, signal)",
      "holder.close(now);",
      "holder.signal(body.signal)",
      "holder.respawn(pty, child, spec.generation);",
      "holder.retire(child);",
      "use crate::session::Ending;",
      "use crate::session::{self, Ending, Session};",
      "use bazhen_holder::session::{Session, Sweep};",
    ];
    const unrelated = [
      "match ending { Ending::Newline => {} }",
      "pub enum Ending { Newline, Wrap }",
      "struct Session; let s = Session;",
      "use bazhen_holder_engine::encode::Ending;",
      "use crate::session::{Sweep, member_state};",
    ];
    expect(sources.filter((source) => !isSignallingSource("a.rs", source))).toEqual([]);
    expect(unrelated.filter((source) => isSignallingSource("a.rs", source))).toEqual([]);
  });

  it("doesn't count a file that only mentions one", () => {
    expect(isSignallingSource("a.ts", "// signalGroup(child)\nconst x = 'killHolder';")).toBe(
      false,
    );
    expect(
      isSignallingSource("a.rs", '// bazhen_test_signal::signal(p)\nlet s = "bazhen_test_signal";'),
    ).toBe(false);
  });
});

describe("signalling tests", () => {
  it("counts a Rust test ignored as signalling, and the holder and soak suites", () => {
    const ignored =
      '#[test]\n#[ignore = "signals processes; runs in make test-real ARGS=rust"]\nfn t() {}';
    expect(isSignallingTest("crates/x/tests/a.rs", ignored)).toBe(true);
    expect(isSignallingTest("tests/holder/holder.test.ts", "")).toBe(true);
    expect(isSignallingTest("tests/soak/soak.test.ts", "")).toBe(true);
  });

  it("doesn't count a test ignored for another reason, or one quoting the attribute", () => {
    expect(isSignallingTest("a.rs", '#[ignore = "slow"]\nfn t() {}')).toBe(false);
    expect(isSignallingTest("a.rs", '#[ignore = "signals processes"]\nfn t() {}')).toBe(false);
    expect(isSignallingTest("a.rs", "#[ignore]\nfn t() {}")).toBe(false);
    const quoted = 'let a = "x"; let s = "#[ignore = \\"signals processes\\"]";';
    expect(isSignallingTest("a.rs", quoted)).toBe(false);
    expect(isSignallingTest("tests/support/holder-setup.ts", "")).toBe(false);
  });

  it("matches the reason among other strings, by its position", () => {
    const source =
      'const A: &str = "a";\n#[ignore = "signals processes; runs in make test-real ARGS=rust"]\nfn t() {}';
    expect(isSignallingTest("a.rs", source)).toBe(true);
  });
});
