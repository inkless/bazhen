import { spawn } from "node:child_process";
import { homedir } from "node:os";
import type { Readable, Writable } from "node:stream";

/** The most that is kept of what ssh and the login there complain of, in characters. */
const COMPLAINT_MAX = 4_096;
/** How long what ssh wrote last may take to come once it has ended: a helper of its may hold on. */
const LAST_WORDS_MS = 500;

/**
 * Runs the command there. A login shell is asked where `bazhen` isn't on the short path a command
 * over ssh gets. Written so that sh, bash, zsh and fish all read it.
 */
export const COMMAND =
  "command -v bazhen > /dev/null && exec bazhen remote app; " +
  'exec "$SHELL" -lc "exec bazhen remote app"';

/** How ssh runs: it asks nothing, trusts no new host, lends nothing of this computer's, and ends by
 * itself some 10 s after the other side fell silent. */
const OPTIONS: readonly string[] = [
  "BatchMode=yes",
  "StrictHostKeyChecking=yes",
  "ConnectTimeout=10",
  "ServerAliveInterval=5",
  "ServerAliveCountMax=2",
  "ForwardAgent=no",
  "ForwardX11=no",
  "Tunnel=no",
  "PermitLocalCommand=no",
  "RemoteCommand=none",
  // A master would outlive the app, and let any program here in there.
  "ControlMaster=no",
  "ControlPath=none",
  // The person's own forwards are opened too; one whose port is taken mustn't end the line.
  "ExitOnForwardFailure=no",
];

/** Whether `text` may stand for a computer: what ssh takes, and never what it reads as an option. */
export function isDestination(text: string): boolean {
  const [, rest = ""] = /^(?:ssh:\/\/)?(.*)$/s.exec(text) ?? [];
  return text.length <= 255 && /^(?:[\w.%][\w.%-]*@)?[\w.:%[][\w.:%[\]-]*$/.test(rest);
}

/** Where a call leads: a socket of this computer's, joined to `port` on the other's `127.0.0.1`. */
export interface Forward {
  readonly socket: string;
  readonly port: number;
}

/** How a call ended: `code` is ssh's, null where there is none, as with no ssh here. */
export interface Ended {
  readonly code: number | null;
  /** What was complained of, as it came: it may hold anything. */
  readonly complaint: string;
  /** ssh couldn't be started. */
  readonly isMissing: boolean;
}

/** What is heard of a call. */
export interface Hears {
  said(bytes: Uint8Array): void;
  /** Once, and nothing after it. */
  ended(how: Ended): void;
}

/** A call to another computer. */
export interface Call {
  say(line: string): void;
  /** Ends its input. The command there ends by that, and ssh by the command. No signal is sent. */
  hangUp(): void;
}

/** ssh's arguments for `destination`. */
export function argumentsFor(destination: string, forward: Forward | null): string[] {
  if (!isDestination(destination)) throw new Error("no computer ssh could reach is named so");
  const leads =
    forward === null ? [] : ["-L", `${forward.socket}:127.0.0.1:${String(forward.port)}`];
  const options = OPTIONS.flatMap((option) => ["-o", option]);
  return ["-T", ...options, ...leads, "--", destination, COMMAND];
}

/** `env` without what is Bazhen's and Electron's own, which a host might be sent. */
export const environmentFor = (env: NodeJS.ProcessEnv): NodeJS.ProcessEnv =>
  Object.fromEntries(
    Object.entries(env).filter(([name]) => !/^(?:BAZHEN|ELECTRON|CHROME|NODE)_/.test(name)),
  );

/** An ssh that was started, as far as a call needs it. */
export interface Running {
  readonly stdin: Writable;
  readonly stdout: Readable;
  readonly stderr: Readable;
  on(event: "error", listener: () => void): unknown;
  on(event: "exit" | "close", listener: (code: number | null) => void): unknown;
}

/** Runs the person's own ssh to `destination`, and `bazhen remote app` there. */
export function call(
  destination: string,
  forward: Forward | null,
  hears: Hears,
  env: NodeJS.ProcessEnv = process.env,
): Call {
  const ssh = spawn("ssh", argumentsFor(destination, forward), {
    cwd: homedir(),
    env: environmentFor(env),
    stdio: ["pipe", "pipe", "pipe"],
  });
  return callThrough(ssh, hears);
}

/** The call that goes through `ssh`, which it starts no more than it ends. */
export function callThrough(ssh: Running, hears: Hears): Call {
  let complaint = "";
  let isOver = false;
  const over = (code: number | null, isMissing: boolean) => {
    if (isOver) return;
    isOver = true;
    hears.ended({ code, complaint, isMissing });
  };

  // Each of the four ends the app if it fails and nobody hears of it. How the call ended is told
  // by the child itself, so a stream's own failure adds nothing.
  ssh.on("error", () => over(null, true));
  ssh.stdin.on("error", () => undefined);
  ssh.stdout.on("error", () => undefined);
  ssh.stderr.on("error", () => undefined);

  ssh.stdout.on("data", (bytes: Uint8Array) => {
    if (!isOver) hears.said(bytes);
  });
  ssh.stderr.setEncoding("utf8").on("data", (text: string) => {
    complaint = `${complaint}${text}`.slice(-COMPLAINT_MAX);
  });
  ssh.on("exit", (code) => {
    setTimeout(() => over(code, false), LAST_WORDS_MS);
  });
  ssh.on("close", (code) => over(code, false));

  return {
    say(line) {
      if (!isOver && ssh.stdin.writable) ssh.stdin.write(line);
    },
    hangUp() {
      ssh.stdin.end();
    },
  };
}
