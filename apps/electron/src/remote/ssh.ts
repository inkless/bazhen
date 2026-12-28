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
  // An older ssh doesn't know the last three. Any, as this takes the place of the person's own list.
  "IgnoreUnknown=*",
  "BatchMode=yes",
  // Or a config that keeps ssh quiet keeps from the person why it wasn't let in.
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
  // A master would outlive the app, and let any program here in there.
  "ControlMaster=no",
  "ControlPath=none",
  // The person's own forwards are opened too; one whose port is taken mustn't end the line.
  "ExitOnForwardFailure=no",
  // What a config may say for a host it only forwards to, and the line can't do without.
  "ClearAllForwardings=no",
  "SessionType=default",
  "StdinNull=no",
  "ForkAfterAuthentication=no",
];

/**
 * Whether `text` may stand for a computer: what ssh takes, and never what it reads as an option.
 * A `%` is for a plain address alone, as in `fe80::1%eth0`: ssh decodes one in an `ssh://` name.
 */
export function isDestination(text: string): boolean {
  if (text.length > 255) return false;
  return text.startsWith("ssh://")
    ? /^ssh:\/\/(?:[\w.][\w.-]*@)?[\w.:[][\w.:[\]-]*$/.test(text)
    : /^(?:[\w.][\w.-]*@)?[\w.:[][\w.:%[\]-]*$/.test(text);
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
  /** There is no ssh here. */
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
  /**
   * Ends its input, and hears no more of its output. The command there ends by that, and ssh by the
   * command. No signal is sent.
   */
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

/**
 * `env` without what is Bazhen's and Electron's own, which a host might be sent. The ssh that ours
 * starts for a jump host gets none of our options, so this keeps its questions out of a window.
 */
export const environmentFor = (env: NodeJS.ProcessEnv): NodeJS.ProcessEnv => ({
  ...Object.fromEntries(
    Object.entries(env).filter(([name]) => !/^(?:BAZHEN|ELECTRON|CHROME|NODE)_/.test(name)),
  ),
  SSH_ASKPASS_REQUIRE: "never",
});

/** An ssh that was started, as far as a call needs it. */
export interface Running {
  // Node makes none of them where the app can open no more files.
  readonly stdin?: Writable;
  readonly stdout?: Readable;
  readonly stderr?: Readable;
  on(event: "error", listener: (error: Error) => void): unknown;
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
  const over = (code: number | null, isMissing = false) => {
    if (isOver) return;
    isOver = true;
    hears.ended({ code, complaint, isMissing });
  };

  // Each of the four ends the app if it fails and nobody hears of it. How the call ended is told
  // by the child itself, so a stream's own failure adds nothing.
  ssh.on("error", (error) => {
    const isMissing = Reflect.get(error, "code") === "ENOENT";
    if (!isMissing) complaint = `ssh couldn't be started: ${error.message}`;
    over(null, isMissing);
  });
  ssh.stdin?.on("error", () => undefined);
  ssh.stdout?.on("error", () => undefined);
  ssh.stderr?.on("error", () => undefined);

  ssh.stdout?.on("data", (bytes: Uint8Array) => {
    if (!isOver) hears.said(bytes);
  });
  ssh.stderr?.setEncoding("utf8").on("data", (text: string) => {
    complaint = `${complaint}${text}`.slice(-COMPLAINT_MAX);
  });
  ssh.on("exit", (code) => {
    setTimeout(() => over(code), LAST_WORDS_MS);
  });
  ssh.on("close", (code) => over(code));

  return {
    say(line) {
      if (!isOver && ssh.stdin?.writable === true) ssh.stdin.write(line);
    },
    hangUp() {
      ssh.stdin?.end();
      // Whatever still comes would take this computer's time for nothing.
      ssh.stdout?.destroy();
    },
  };
}
