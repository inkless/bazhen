// DO NOT MERGE: a temporary measurement for a draft control PR. It puts a `git` first on PATH
// that appends one redacted line per call to a log, then execs the real git: it never blocks,
// kills or times out anything. Teardown lists the git, ssh, claude and codex processes still
// alive, and prints only counts to the job log; the log and the survivors go to an artifact.
// Redaction: no environment variable is logged; a parent is logged by its comm and argv[0]'s
// basename only; URL userinfo, query and fragment, any argument naming a credential, and
// anything token-shaped are replaced.

import {
  accessSync,
  appendFileSync,
  chmodSync,
  constants as FS,
  existsSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  readlinkSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";

export const SHIM_DIR = "/tmp/bz-git-shim";
const LOG = join(SHIM_DIR, "log");
const SURVIVORS = join(SHIM_DIR, "survivors");

// The same rules as the shim's sed, in the same order.
const CREDENTIAL =
  /(authori[sz]ation|bearer|token|pass(word|wd)?|secret|extraheader|cookie|api[_-]?key|helper)/i;
export function redact(s: string): string {
  return s
    .replace(/([a-zA-Z][a-zA-Z0-9+.-]*:\/\/)[^/@\s\]]*@/g, "$1REDACTED@")
    .replace(/(:\/\/[^\s\]?#]*)[?#][^\s\]]*/g, "$1?REDACTED")
    .replace(/(gh[pousr]_|github_pat_|sk-ant-|sk-|xox[bp]-)[A-Za-z0-9_-]+/g, "TOKEN")
    .replace(/[A-Za-z0-9+=_-]{32,}/g, "TOKEN");
}
const arg = (a: string) => (CREDENTIAL.test(a) ? "[REDACTED]" : `[${redact(a).slice(0, 200)}]`);

const SHIM = `#!/bin/sh
# Exec-only: log one redacted line, then run the real git.
{
  printf 'git pid=%s %s cwd=%s argv=' "$$" "$(sed 's/.*) //' /proc/$$/stat 2>/dev/null | awk '{print "ppid="$2" pgid="$3" sid="$4}')" "$PWD"
  printf '[%s] ' "$@"
  p=$PPID; i=0
  while [ -n "$p" ] && [ "$p" -gt 1 ] && [ $i -lt 10 ]; do
    printf ' <- %s:%s:%s sid=%s pgid=%s' "$p" "$(cat /proc/$p/comm 2>/dev/null)" "$(tr '\\0' '\\n' < /proc/$p/cmdline 2>/dev/null | head -n1 | sed 's#.*/##')" \\
      "$(sed 's/.*) //' /proc/$p/stat 2>/dev/null | awk '{print $4}')" "$(sed 's/.*) //' /proc/$p/stat 2>/dev/null | awk '{print $3}')"
    p=$(awk '/^PPid:/{print $2}' /proc/$p/status 2>/dev/null); i=$((i+1))
  done
  printf '\\n'
} 2>/dev/null | sed -E \\
  -e 's,\\[[^]]*(authori[sz]ation|bearer|token|pass(word|wd)?|secret|extraheader|cookie|api[_-]?key|helper)[^]]*\\],[REDACTED],gI' \\
  -e 's,([a-zA-Z][a-zA-Z0-9+.-]*://)[^/@ ]*@,\\1REDACTED@,g' \\
  -e 's,(://[^] ?#]*)[?#][^] ]*,\\1?REDACTED,g' \\
  -e 's,(gh[pousr]_|github_pat_|sk-ant-|sk-|xox[bp]-)[A-Za-z0-9_-]+,TOKEN,g' \\
  -e 's,[A-Za-z0-9+=_-]{32}[A-Za-z0-9+=_-]*,TOKEN,g' \\
  | sed "s/^/$(date +%T.%N) /" >> ${LOG} 2>/dev/null
exec REAL_GIT "$@"
`;

export function installGitShim(): void {
  const real = (process.env["PATH"] ?? "")
    .split(":")
    .map((d) => join(d, "git"))
    .find((f) => {
      try {
        accessSync(f, FS.X_OK);
        return true;
      } catch {
        return false;
      }
    });
  if (real === undefined) return;
  mkdirSync(SHIM_DIR, { recursive: true });
  writeFileSync(join(SHIM_DIR, "git"), SHIM.replace("REAL_GIT", real));
  chmodSync(join(SHIM_DIR, "git"), 0o755);
  process.env["PATH"] = `${SHIM_DIR}:${process.env["PATH"] ?? ""}`;
}

function counts(xs: string[]): string {
  return [...xs.reduce((m, x) => m.set(x, (m.get(x) ?? 0) + 1), new Map<string, number>())]
    .map(([k, v]) => `${k} x${v}`)
    .join(", ");
}

function stat(pid: string): string[] {
  return readFileSync(`/proc/${pid}/stat`, "utf8").split(") ")[1]?.split(" ") ?? [];
}

export function reportGitShim(): void {
  const lines = existsSync(LOG) ? readFileSync(LOG, "utf8").split("\n").filter(Boolean) : [];
  const subs = new Map<string, number>();
  let remote = 0;
  for (const l of lines) {
    const args = [...(l.split(" argv=")[1] ?? "").matchAll(/\[([^\]]*)\]/g)].map((m) => m[1] ?? "");
    let i = 0;
    while (i < args.length && ["-c", "-C", "--git-dir"].includes(args[i] ?? "")) i += 2;
    const sub = args[i] ?? "?";
    subs.set(sub, (subs.get(sub) ?? 0) + 1);
    if (/^(clone|fetch|ls-remote|pull|push|remote-https?)$/.test(sub) || /:\/\/|git@/.test(l))
      remote++;
  }
  const survivors: string[] = [];
  for (const pid of readdirSync("/proc").filter((n) => /^\d+$/.test(n))) {
    try {
      const comm = readFileSync(`/proc/${pid}/comm`, "utf8").trim();
      if (!/^(git|ssh$|claude|codex)/.test(comm)) continue;
      const [, ppid, pgid, sid] = stat(pid);
      const argv = readFileSync(`/proc/${pid}/cmdline`, "utf8").split("\0").filter(Boolean);
      let leader = "?";
      try {
        leader = readFileSync(`/proc/${sid}/comm`, "utf8").trim();
      } catch {
        leader = "gone";
      }
      let cwd = "?";
      try {
        cwd = redact(readlinkSync(`/proc/${pid}/cwd`));
      } catch {
        // unreadable
      }
      const head = comm.startsWith("git") ? argv.map(arg).join(" ") : "-";
      survivors.push(
        `${pid} ppid=${ppid} pgid=${pgid} sid=${sid} sid-leader=${leader} ${comm} cwd=${cwd} argv=${head}`,
      );
    } catch {
      // gone
    }
  }
  appendFileSync(SURVIVORS, survivors.map((s) => `${s}\n`).join(""));
  process.stdout.write(
    `GITSHIM ${lines.length} git calls, ${remote} remote; by subcommand: ${[...subs].map(([k, v]) => `${k} x${v}`).join(", ")}\n` +
      `GITSHIM survivors at teardown: ${survivors.length === 0 ? "none" : counts(survivors.map((s) => s.split(" ")[5] ?? "?"))}\n`,
  );
}
