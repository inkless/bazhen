// Reads the sampler's ps and top snapshots and prints the build's memory by process at its peak.
// Usage: node peak.mjs <dir> <root pid> <sampler pid>
import { readFileSync, readdirSync } from "node:fs";

const [dir, rootArg, samplerArg] = process.argv.slice(2);
const root = Number(rootArg);
const sampler = Number(samplerArg);
const MIB = 1024 * 1024;
const unit = { B: 1, K: 1024, M: MIB, G: 1024 * MIB };

const parsePs = (text) => {
  const rows = new Map();
  for (const line of text.split("\n")) {
    const m = /^\s*(\d+)\s+(\d+)\s+(\d+)\s+(.*)$/.exec(line);
    if (m) rows.set(Number(m[1]), { ppid: Number(m[2]), rss: Number(m[3]) * 1024, cmd: m[4] });
  }
  return rows;
};
const parseTop = (text) => {
  const mem = new Map();
  for (const line of text.split("\n")) {
    const m = /^\s*(\d+)\s+([\d.]+)([BKMG])[+-]?\s*$/.exec(line);
    if (m) mem.set(Number(m[1]), Number(m[2]) * unit[m[3]]);
  }
  return mem;
};
const tree = (rows) => {
  const kids = new Map();
  for (const [pid, r] of rows) kids.set(r.ppid, [...(kids.get(r.ppid) ?? []), pid]);
  const out = [];
  const stack = [root];
  while (stack.length) {
    const pid = stack.pop();
    if (pid === sampler || out.includes(pid)) continue;
    out.push(pid);
    stack.push(...(kids.get(pid) ?? []));
  }
  return out.filter((p) => rows.has(p));
};
const label = (cmd) => {
  const exe = cmd.split(" ")[0].split("/").pop();
  const crate = / --crate-name (\S+)/.exec(cmd)?.[1];
  if (!crate) return exe;
  const kind = cmd.includes(" --test") ? "test" : (/ --crate-type (\S+)/.exec(cmd)?.[1] ?? "?");
  return `${exe} ${crate} (${kind})`;
};
const kindOf = (cmd) => {
  const exe = cmd.split(" ")[0].split("/").pop();
  if (exe === "rustc" || exe.startsWith("rustc")) return "rustc";
  if (["ld", "ld64", "cc", "clang", "ld-prime"].includes(exe)) return "linker";
  return "other";
};
const gib = (b) => (b / (1024 * MIB)).toFixed(2);
const mib = (b) => Math.round(b / MIB);

const indices = readdirSync(dir)
  .filter((f) => f.startsWith("ps."))
  .map((f) => Number(f.slice(3)))
  .sort((a, b) => a - b);
const samples = indices.map((i) => {
  const rows = parsePs(readFileSync(`${dir}/ps.${i}`, "utf8"));
  let top = new Map();
  try {
    top = parseTop(readFileSync(`${dir}/top.${i}`, "utf8"));
  } catch {}
  const pids = tree(rows);
  const procs = pids.map((pid) => ({
    pid,
    rss: rows.get(pid).rss,
    foot: top.get(pid) ?? 0,
    cmd: rows.get(pid).cmd,
  }));
  return {
    i,
    procs,
    rss: procs.reduce((s, p) => s + p.rss, 0),
    foot: procs.reduce((s, p) => s + p.foot, 0),
    rustc: procs.filter((p) => kindOf(p.cmd) === "rustc").length,
  };
});

console.log(`samples: ${samples.length}`);
console.log(`most rustc at once: ${Math.max(...samples.map((s) => s.rustc))}`);
const show = (title, s) => {
  console.log(`\n== ${title}: sample ${s.i}, tree RSS ${gib(s.rss)} GiB, footprint ${gib(s.foot)} GiB, ${s.rustc} rustc`);
  const byKind = {};
  for (const p of s.procs) {
    const k = kindOf(p.cmd);
    byKind[k] ??= { n: 0, rss: 0, foot: 0 };
    byKind[k].n += 1;
    byKind[k].rss += p.rss;
    byKind[k].foot += p.foot;
  }
  for (const [k, v] of Object.entries(byKind))
    console.log(`  ${k}: ${v.n} process(es), RSS ${mib(v.rss)} MiB, footprint ${mib(v.foot)} MiB`);
  for (const p of [...s.procs].sort((a, b) => b.rss - a.rss))
    console.log(`  ${String(mib(p.rss)).padStart(6)} MiB RSS ${String(mib(p.foot)).padStart(6)} MiB foot  ${label(p.cmd)}`);
};
if (samples.length) {
  show("peak by RSS", samples.reduce((a, b) => (b.rss > a.rss ? b : a)));
  show("peak by footprint", samples.reduce((a, b) => (b.foot > a.foot ? b : a)));
  const targets = new Map();
  for (const s of samples)
    for (const p of s.procs) {
      if (kindOf(p.cmd) === "other") continue;
      const key = label(p.cmd);
      const t = targets.get(key) ?? { rss: 0, foot: 0 };
      targets.set(key, { rss: Math.max(t.rss, p.rss), foot: Math.max(t.foot, p.foot) });
    }
  console.log("\n== each compile or link's own peak, largest 25");
  for (const [k, v] of [...targets].sort((a, b) => b[1].rss - a[1].rss).slice(0, 25))
    console.log(`  ${String(mib(v.rss)).padStart(6)} MiB RSS ${String(mib(v.foot)).padStart(6)} MiB foot  ${k}`);
}
