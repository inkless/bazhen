// What `ps` shows of a process, read the one way every check of a pid reads it: in the C locale
// and UTC, within a timeout, and as absent only when it provably has no process. And the one test
// of a directory a server or a holder keeps its sockets in.

import { execFile } from "node:child_process";
import { existsSync, statSync } from "node:fs";
import { promisify } from "node:util";
import { heard } from "./child.ts";

const run = promisify(execFile);
const TIMEOUT_MS = 5_000;

/** Why `root` can't hold a server: it must be a directory only this user can enter. */
export function rootRefusal(root: string, uid: number): string | undefined {
  if (!existsSync(root)) return `its root ${root} does not exist`;
  const stat = statSync(root);
  if (!stat.isDirectory()) return `its root ${root} is not a directory`;
  if (stat.uid !== uid) return `its root ${root} belongs to another user`;
  if ((stat.mode & 0o077) !== 0) return `its root ${root} is open to other users`;
  return undefined;
}

/** One process as `ps` describes it: its command, start (epoch seconds) and argument line. */
export interface ProcessFacts {
  readonly comm: string;
  readonly start: number;
  readonly args: string;
}

/**
 * What `ps` showed of a pid: the process, provably none (`absent`), or nothing that can be relied
 * on (`unreadable`: an unexpected exit or a line that won't parse).
 */
export type PsReading = ProcessFacts | "absent" | "unreadable";

/** How far a process's start, as `ps` prints it, may lie from a recorded one, as tmux's `#{start_time}`. */
export const START_SKEW_S = 2;
const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/** `ps -o lstart=` in the C locale and UTC, `Thu Nov 12 17:10:38 2026`, as epoch seconds. */
export function parseLstart(text: string): number | undefined {
  const match = /^\w{3} +(\w{3}) +(\d{1,2}) (\d{2}):(\d{2}):(\d{2}) (\d{4})$/.exec(text.trim());
  if (match === null) return undefined;
  const [, mon = "", day, h, m, sec, year] = match;
  const month = MONTHS.indexOf(mon);
  if (month === -1) return undefined;
  return Date.UTC(Number(year), month, Number(day), Number(h), Number(m), Number(sec)) / 1000;
}

/** One line of `ps -o lstart=,<column>=`: the start, then the column, which may hold spaces. */
export function parsePsLine(line: string): { start: number; rest: string } | undefined {
  const match = /^(\w{3} +\w{3} +\d{1,2} \d{2}:\d{2}:\d{2} \d{4}) +(.+)$/.exec(line.trim());
  const start = parseLstart(match?.[1] ?? "");
  const rest = match?.[2];
  return start === undefined || rest === undefined ? undefined : { start, rest };
}

const PS_ENV = { LC_ALL: "C", TZ: "UTC", PATH: process.env["PATH"] ?? "/usr/bin:/bin" };

/**
 * What `ps` shows of `pid`. Two calls, since macOS cuts the command to 16 characters unless it is
 * the last column; each also prints the start, and the two must agree, so both describe one
 * process. It exits 1 and prints nothing for a pid with no process; any other failure, a line that
 * won't parse, or two that disagree, is unreadable rather than absent.
 */
export async function readProcess(pid: number): Promise<PsReading> {
  const ps = async (column: "comm" | "args") => {
    const args = ["-ww", "-p", String(pid), "-o", `lstart=,${column}=`];
    const { stdout } = await heard(run("ps", args, { env: PS_ENV, timeout: TIMEOUT_MS }));
    return parsePsLine(stdout);
  };
  try {
    const comm = await ps("comm");
    const args = await ps("args");
    if (comm === undefined || args === undefined || comm.start !== args.start) return "unreadable";
    return { start: comm.start, comm: comm.rest, args: args.rest };
  } catch (err) {
    return psFailure(err);
  }
}

/** A failed `ps -p`: absent only for exit 1 with nothing printed, as for a pid with no process. */
export function psFailure(err: unknown): "absent" | "unreadable" {
  const quiet = (key: string) => String(Reflect.get(Object(err), key) ?? "").trim() === "";
  const code = Reflect.get(Object(err), "code");
  return code === 1 && quiet("stdout") && quiet("stderr") ? "absent" : "unreadable";
}
