import { z } from "zod";
import { hasLoneSurrogate } from "./holder.ts";
import { INVISIBLE, showable } from "./text.ts";
import { TuiTheme } from "./theme.ts";
import { Id, IdempotencyKey } from "./ids.ts";

/**
 * Why a shell failed to start: its runtime refused to open it, or the daemon restarted while it
 * was opening.
 */
export const ShellFailure = z.object({
  reason: z.enum(["open_rejected", "daemon_restart"]),
});
export type ShellFailure = z.infer<typeof ShellFailure>;

/**
 * A terminal running on a holder this build can't fully serve. That holder keeps
 * running until it is ended, by its pid when the daemon can't speak to it; a new terminal, by a
 * relaunch or a restart, then runs on a current holder. `holderPid` is null when unrecorded.
 */
export const NeedsRestart = z.object({
  holderPid: z.number().int().positive().nullable(),
  /**
   * The holder speaks an older major this build still serves, so the terminal works and closes
   * as usual; otherwise it speaks none this build does, and can be neither served nor closed.
   */
  served: z.boolean().default(false),
});
export type NeedsRestart = z.infer<typeof NeedsRestart>;

export const TerminalState = z.enum([
  "creating",
  "running",
  "exited",
  "unknown",
  "lost",
  "closing",
  "closed",
  "failed",
]);
export type TerminalState = z.infer<typeof TerminalState>;

/** A command on a shell: each is a `POST /v1/shells/:id/<command>`. */
export const ShellCommand = z.enum(["close", "restart", "rename", "unlink"]);
export type ShellCommand = z.infer<typeof ShellCommand>;

/**
 * The most UTF-8 bytes of a command line kept to type back. A longer one is dropped, never cut:
 * typing back part of a command is typing a different one.
 */
export const COMMAND_LINE_MAX_BYTES = 2048;

const encoder = new TextEncoder();

/**
 * A line the user ran at a shell's prompt, as their shell reported it, kept to type back into
 * the shell's replacement without Enter. A control character there is a key, not text: a newline
 * or carriage return would run the line, and an escape would drive the line editor. A line that
 * starts with a space is one the user kept out of their history, so it is kept out of this too.
 */
export const ShellCommandLine = z
  .string()
  .min(1)
  .refine((line) => !line.startsWith(" "), {
    message: "a line starting with a space is kept out of history, so it isn't kept",
  })
  .refine((line) => showable(line) && !hasLoneSurrogate(line), {
    message: "a command line can't hold control characters or bidirectional overrides",
  })
  .refine((line) => !INVISIBLE.test(line), {
    message: "a command line can't hold a character that draws as nothing",
  })
  .refine((line) => encoder.encode(line).length <= COMMAND_LINE_MAX_BYTES, {
    message: `a command line is at most ${COMMAND_LINE_MAX_BYTES} bytes`,
  });

/**
 * A plain terminal running the user's own shell, beside the agents (foundation-design §4.8).
 * It never exits into `exited`: a shell whose process ends is closed at once.
 */
export const Shell = z.object({
  id: Id("term"),
  environmentId: Id("env"),
  state: TerminalState,
  generation: z.number().int().nonnegative(),
  /** The directory it was opened in. */
  cwd: z.string(),
  /** The agent it is shown with, whose close takes it; null for a standalone shell. */
  linkedAgentId: Id("agent").nullable(),
  /** A name the user gave it; without one, a client names it from its directory. */
  name: z.string().nullable().default(null),
  /**
   * What runs in its foreground when that isn't the shell, by name, and since when, as the
   * daemon last saw it; null at the shell's prompt.
   */
  foreground: z.object({ command: z.string(), since: z.iso.datetime() }).nullable().default(null),
  /** The theme it was opened for, which it is drawn in and tells programs that ask. */
  theme: TuiTheme,
  /** As an agent's: null while the runtime holds no terminal for it. */
  attachCommand: z.string().nullable(),
  commands: z.array(ShellCommand),
  /**
   * A lost shell whose last line its shell integration kept: a restart can type it back at the
   * new shell's prompt (`retype`). The line itself goes only to the user's own clients, as
   * `lastCommand`; never to an agent.
   */
  retypeable: z.boolean().default(false),
  /** Set while it runs on a holder this build can't fully serve; null otherwise. */
  needsRestart: NeedsRestart.nullable().default(null),
  /** When it began opening, while it is still being opened; absent otherwise. */
  creatingSince: z.iso.datetime().optional(),
  /** When it was opened; null only from a daemon older than it. */
  openedAt: z.iso.datetime().nullable().default(null),
  /**
   * The line a restart would type back, exactly while it is `retypeable`, to the user's own
   * clients; null otherwise, and always to an agent. It may hold a secret typed at the shell's
   * prompt: it is shown only to offer it back, never logged.
   */
  lastCommand: ShellCommandLine.nullable().default(null),
  /**
   * The directory its shell was last seen in, `cwd` until the daemon first reads one; null only
   * from a daemon older than it.
   */
  currentCwd: z.string().nullable().default(null),
  /**
   * Why it failed to start, while it is `failed`; null otherwise. A failed shell stays listed,
   * offering only `close`, until the user closes it.
   */
  failure: ShellFailure.nullable().default(null),
  /**
   * Whether a holder was ever recorded for it: false while it is opening, and for one closing
   * that never started, as one given up on opening is; null only from a daemon older than it.
   */
  started: z.boolean().nullable().default(null),
  /**
   * When the daemon gives up opening it, while it is still being opened: it is then closed, once
   * whatever may yet answer for it is. Null otherwise, and from a daemon older than it.
   */
  givesUpAt: z.iso.datetime().nullable().default(null),
  /**
   * Whether Bazhen gave up opening it: it is closing, never having started, on the daemon's own
   * finding, not on a close the user or its agent's close asked for. False from a daemon older
   * than it.
   */
  givenUp: z.boolean().default(false),
});
export type Shell = z.infer<typeof Shell>;

/**
 * Opens a shell: linked to an agent, in that agent's directory, or standalone in `cwd` (an
 * absolute path, `~` or `~/…`), the daemon user's home when none is named.
 */
export const OpenShellRequest = z
  .object({
    idempotencyKey: IdempotencyKey,
    linkedAgentId: Id("agent").optional(),
    cwd: z.string().min(1).optional(),
    theme: TuiTheme.optional(),
  })
  .refine((r) => r.linkedAgentId === undefined || r.cwd === undefined, {
    message: "a linked shell opens in its agent's directory, so it takes no cwd",
  });
export type OpenShellRequest = z.infer<typeof OpenShellRequest>;

/** A program the user was shown running in a shell, and chose to end with it. */
export const BusyShell = z.object({ terminalId: Id("term"), program: z.string().max(200) });
export type BusyShell = z.infer<typeof BusyShell>;

/** Ends a shell and everything running in it; a lost shell is only taken off the list. */
export const CloseShellRequest = z.object({
  idempotencyKey: IdempotencyKey,
  generation: z.number().int().nonnegative(),
  /**
   * Close even though a program other than the shell is in the foreground. Without it such a
   * close is refused as `busy`, naming that program, so the user is asked first.
   */
  confirmBusy: z.boolean().optional(),
  /**
   * The program the user was shown running, and confirmed: the close ends that one, and is still
   * refused as `busy` if another runs by then.
   */
  confirmedProgram: z.string().max(200).optional(),
  /** As an agent's close: records closed a shell whose old server can't be shown gone. */
  force: z.boolean().optional(),
});
export type CloseShellRequest = z.infer<typeof CloseShellRequest>;

/** Opens a new shell in a lost one's directory, beside the same agent if it still runs (§4.8). */
export const RestartShellRequest = z.object({
  idempotencyKey: IdempotencyKey,
  generation: z.number().int().nonnegative(),
  theme: TuiTheme.optional(),
  /**
   * Type the lost shell's last line at the new shell's first prompt, without Enter; refused for
   * a shell that isn't `retypeable`.
   */
  retype: z.literal(true).optional(),
});
export type RestartShellRequest = z.infer<typeof RestartShellRequest>;

/** A shell's name, as a person gives it, which a client draws. */
export const ShellName = z
  .string()
  .trim()
  .min(1)
  .max(80)
  .refine((name) => showable(name), {
    message: "a shell's name can't hold control characters or bidirectional overrides",
  });

/**
 * What a shell's integration reports over the daemon's socket, as the shell starts running a
 * line: never over HTTP. `token` is the shell's own, from its environment.
 */
export const ShellReport = z.object({
  token: z.string().min(1).max(128),
  /**
   * When the shell started running the line, in microseconds since the epoch: a report earlier
   * than the kept one, arriving late, changes nothing.
   */
  at: z.number().int().nonnegative().max(Number.MAX_SAFE_INTEGER),
  /** The line, or null for one its client couldn't send whole: too long, or not UTF-8. */
  command: z.string().max(COMMAND_LINE_MAX_BYTES).nullable(),
});
export type ShellReport = z.infer<typeof ShellReport>;

/**
 * What a shell's integration reports over the daemon's socket once, at the shell's first prompt:
 * its line editor is reading, so a line can be typed back. `brackets` says the
 * editor reads a paste marked with the bracketed-paste sequences even before it has asked for
 * bracketed paste, so the daemon marks it itself. Only a shell's own integration says so: no
 * request from a client carries it.
 */
export const ShellPrompt = z.object({
  token: ShellReport.shape.token,
  brackets: z.boolean().optional(),
});
export type ShellPrompt = z.infer<typeof ShellPrompt>;

/**
 * What a shell's integration reports over the daemon's socket instead of `ShellPrompt`, once, at
 * the first prompt of a shell that won't take a line typed back: a line held for it is dropped
 * at once. It has a route of its own, so a daemon that predates it answers 404 rather than read
 * it as a prompt. Only a shell's own integration says so: no request from a client carries it.
 */
export const ShellDecline = z.object({ token: ShellReport.shape.token });
export type ShellDecline = z.infer<typeof ShellDecline>;

export const RenameShellRequest = z.object({
  idempotencyKey: IdempotencyKey,
  name: ShellName.nullable(),
});
export type RenameShellRequest = z.infer<typeof RenameShellRequest>;

/**
 * Makes a linked shell standalone: its agent's close no longer takes it. It keeps running as it
 * is, and is never linked again.
 */
export const UnlinkShellRequest = z.object({
  idempotencyKey: IdempotencyKey,
  generation: z.number().int().nonnegative(),
});
export type UnlinkShellRequest = z.infer<typeof UnlinkShellRequest>;

/** What a command on a shell produced: the events it recorded, none if there was nothing to do. */
export const ShellCommandResponse = z.object({
  /** The shell the command was on; a restart's new shell. */
  terminalId: Id("term"),
  eventIds: z.array(z.number().int().positive()),
});
export type ShellCommandResponse = z.infer<typeof ShellCommandResponse>;
