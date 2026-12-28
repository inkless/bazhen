import { z } from "zod";
import { Id, IdempotencyKey } from "./ids.ts";
import {
  DENIAL_REASON_RULE,
  MESSAGE_TEXT_RULE,
  REASON_ON_DENIAL_RULE,
  noteSafe,
  saysWhy,
  whyOnlyWithDenial,
} from "./text.ts";
import { ProtocolVersion } from "./version.ts";

/** foundation-design §4.7. */
export const MailboxState = z.enum([
  "queued",
  "offered",
  "emitted",
  "seen",
  "queued_in_codex",
  "delivered",
  "undeliverable",
]);
export type MailboxState = z.infer<typeof MailboxState>;

export const AttentionState = z.enum(["open", "closed"]);
export type AttentionState = z.infer<typeof AttentionState>;

/** Why an attention item closed (foundation-design §4.6, §5.6, §5.8). */
export const AttentionCloseReason = z.enum([
  "answered",
  "answered_in_tui",
  "timed_out",
  "superseded",
  "agent_closed",
  "stale",
  /** The human replied, as mail to the agent or as the answer to its question. */
  "replied",
  /** The human saw it and put it away. */
  "dismissed",
  /** The human sent the undelivered message again, as a new one. */
  "resent",
]);
export type AttentionCloseReason = z.infer<typeof AttentionCloseReason>;

export const ApprovalDecision = z.enum(["allow", "deny"]);
export type ApprovalDecision = z.infer<typeof ApprovalDecision>;

export const Message = z.object({ id: Id("msg"), agentId: Id("agent"), state: MailboxState });
export type Message = z.infer<typeof Message>;

/**
 * A message one agent sent another through its harness's own channel, which Bazhen saw sent and
 * can't follow further (foundation-design §5.6).
 */
export const ObservedMessage = z.object({
  id: Id("obs"),
  from: Id("agent"),
  to: Id("agent"),
  summary: z.string(),
  /** Whether the harness said it was sent. */
  accepted: z.boolean(),
  /** When it was sent, as an ISO timestamp. */
  at: z.iso.datetime(),
});
export type ObservedMessage = z.infer<typeof ObservedMessage>;

/**
 * What an item is about (foundation-design §4.6): a harness asking to run a tool, a question
 * the agent asked, a turn that failed, mail that could not be delivered, something the agent or
 * a task raised for the human, or an agent whose harness hasn't come up, as when its TUI shows
 * a dialog only the human can answer in its terminal (`stuck_starting`).
 */
export const AttentionKind = z.enum([
  "approval",
  "question",
  "failed",
  "undeliverable",
  "escalation",
  "task_done",
  "stuck_starting",
]);
export type AttentionKind = z.infer<typeof AttentionKind>;

/** What the human can do about an open item now; the daemon decides, the client never guesses. */
export const AttentionAction = z.enum(["allow", "deny", "reply", "resend", "dismiss"]);
export type AttentionAction = z.infer<typeof AttentionAction>;

/** A field of an approval's detail. */
export const ApprovalDetailField = z.enum(["tool", "command", "path", "cwd", "files", "input"]);
export type ApprovalDetailField = z.infer<typeof ApprovalDetailField>;

/** The files a permission request would change, a renamed one by both its names. */
export const ApprovalFiles = z.object({
  /** The first of them that fit, each whole. */
  names: z.array(z.string()),
  /** How many there are, those not in `names` among them; null where its harness didn't say. */
  total: z.int().min(0).nullable(),
});
export type ApprovalFiles = z.infer<typeof ApprovalFiles>;

/** Something a tool is called with, by its name there. */
export const ApprovalInput = z.object({
  name: z.string(),
  /** Text as it is, and any other value as JSON. */
  text: z.string(),
  /** Whether `text` is only the start of it. */
  cut: z.boolean(),
  /** Whether it takes away a guard the tool has otherwise, such as its sandbox. */
  loosens: z.boolean(),
});
export type ApprovalInput = z.infer<typeof ApprovalInput>;

/**
 * What a permission request asks to do, as its harness said it. Each field is cut to a length of
 * its own, and `cut` names those that were.
 */
export const ApprovalDetail = z.object({
  /**
   * Claude Code's tool name, Codex's kind of request, `commandExecution` or `fileChange`, or
   * opencode's action, such as `shell` or `edit`.
   */
  tool: z.string(),
  command: z.string().nullable(),
  /**
   * The file or directory it acts on; for a request to change `files`, the directory it asks to
   * write under from then on, if it asks that.
   */
  path: z.string().nullable(),
  /** The directory it runs in. */
  cwd: z.string().nullable(),
  /** Null for a request that isn't to change files, and one asked before the daemon kept them. */
  files: ApprovalFiles.nullable().default(null),
  /** What else the tool is called with; empty for one asked before the daemon kept it. */
  input: z.array(ApprovalInput).default([]),
  /** Why, in the agent's own words: its claim, never a fact of the request. */
  says: z.string().nullable().default(null),
  /** Whether the summary says all of `command`, or of `path` where there is none. */
  titled: z.boolean().default(false),
  cut: z.array(ApprovalDetailField),
});
export type ApprovalDetail = z.infer<typeof ApprovalDetail>;

/** Something that needs the human. */
export const Attention = z.object({
  id: Id("attn"),
  agentId: Id("agent"),
  state: AttentionState,
  closeReason: AttentionCloseReason.nullable(),
  summary: z.string(),
  kind: AttentionKind,
  /** The task it is about, for an item a task raised. */
  taskId: z.string().nullable(),
  /** The message it is about, for mail that could not be delivered. */
  messageId: Id("msg").nullable(),
  /** When it opened, as an ISO timestamp. */
  openedAt: z.iso.datetime(),
  /** Empty once it is closed, and for a question only its terminal can answer. */
  actions: z.array(AttentionAction),
  /**
   * What an approval asks to do: only to the user's own clients, never to an agent, and null for
   * any other kind and for one asked before the daemon kept it.
   */
  detail: ApprovalDetail.nullable().default(null),
});
export type Attention = z.infer<typeof Attention>;

export const SendMessageRequest = z.object({
  idempotencyKey: IdempotencyKey,
  body: z.string().min(1).max(20_000).refine(noteSafe, { message: MESSAGE_TEXT_RULE }),
});
export type SendMessageRequest = z.infer<typeof SendMessageRequest>;

export const SendMessageResponse = z.object({
  messageId: Id("msg"),
  eventIds: z.array(z.number().int().positive()),
});
export type SendMessageResponse = z.infer<typeof SendMessageResponse>;

/**
 * The states a waiting sender stops at: the agent has the message in a prompt it read, or will
 * never get it. `delivered` and `undeliverable` are final. `seen` is not: a turn cut short (Esc,
 * a failed turn, a new session, a daemon restart) puts the message back, and the mailbox offers
 * it again, at least once more, so the agent still gets it unless it bounces.
 */
export const SETTLED: ReadonlySet<MailboxState> = new Set<MailboxState>([
  "seen",
  "delivered",
  "undeliverable",
]);

/** The most a wait for mail holds its request, and the most messages it waits on. */
export const MESSAGE_WAIT_MAX_MS = 600_000;
export const MESSAGE_WAIT_MAX_MESSAGES = 100;

/**
 * `POST /v1/messages/wait`: answered once every message is settled, or at `timeoutMs` with the
 * states then.
 */
export const WaitMessagesRequest = z.object({
  messageIds: z.array(Id("msg")).min(1).max(MESSAGE_WAIT_MAX_MESSAGES),
  timeoutMs: z.number().int().nonnegative().max(MESSAGE_WAIT_MAX_MS),
});
export type WaitMessagesRequest = z.infer<typeof WaitMessagesRequest>;

/** In the order asked. */
export const WaitMessagesResponse = z.object({ messages: z.array(Message) });
export type WaitMessagesResponse = z.infer<typeof WaitMessagesResponse>;

export const AnswerAttentionRequest = z
  .object({
    idempotencyKey: IdempotencyKey,
    decision: ApprovalDecision,
    /** Why the human said no, in words for the agent. Only a denial takes one. */
    reason: z.string().min(1).max(2_000).refine(saysWhy, DENIAL_REASON_RULE).optional(),
  })
  .refine(whyOnlyWithDenial, REASON_ON_DENIAL_RULE);
export type AnswerAttentionRequest = z.infer<typeof AnswerAttentionRequest>;

export const AnswerAttentionResponse = z.object({
  eventIds: z.array(z.number().int().positive()),
  /** Whether the agent was given the denial's reason; absent when the answer had none. */
  reasonGiven: z.boolean().optional(),
});
export type AnswerAttentionResponse = z.infer<typeof AnswerAttentionResponse>;

/** A reply to an item that offers `reply`: the answer to its question, or else mail to the agent. */
export const ReplyAttentionRequest = SendMessageRequest;
export type ReplyAttentionRequest = z.infer<typeof ReplyAttentionRequest>;

export const ReplyAttentionResponse = z.object({
  /**
   * The message carrying the reply, whose delivery the mailbox reports; null when the reply went
   * to the harness as the answer to the question it asked.
   */
  messageId: Id("msg").nullable(),
  eventIds: z.array(z.number().int().positive()),
});
export type ReplyAttentionResponse = z.infer<typeof ReplyAttentionResponse>;

export const DismissAttentionRequest = z.object({ idempotencyKey: IdempotencyKey });
export type DismissAttentionRequest = z.infer<typeof DismissAttentionRequest>;

export const DismissAttentionResponse = AnswerAttentionResponse.pick({ eventIds: true });
export type DismissAttentionResponse = z.infer<typeof DismissAttentionResponse>;

/**
 * Sends an undelivered message's text again, as a new message with attempts of its own: the
 * one given up on stays undeliverable, as every final state does (foundation-design §4.7).
 */
export const ResendAttentionRequest = DismissAttentionRequest;
export type ResendAttentionRequest = z.infer<typeof ResendAttentionRequest>;

export const ResendAttentionResponse = z.object({
  /** The new message carrying the text again. */
  messageId: Id("msg"),
  eventIds: z.array(z.number().int().positive()),
});
export type ResendAttentionResponse = z.infer<typeof ResendAttentionResponse>;

/**
 * The hook client's own contract, apart from the build's protocol: a hook already running in an
 * agent's session outlives a daemon upgrade, so it keeps working while the major is the same.
 * Within a major, `HookRequest` and the hook's reply change only by addition, never renaming,
 * removing or tightening what has shipped, and the minor is bumped with each addition.
 */
export const HOOK_PROTOCOL_VERSION = "1.0";

/**
 * What the hook client sends for every hook a harness runs, over the daemon's Unix socket
 * (foundation-design §5.6). `payload` is the harness's own hook input, passed through.
 */
export const HookRequest = z.object({
  protocolVersion: ProtocolVersion,
  agentId: Id("agent"),
  event: z.string().min(1),
  pid: z.number().int(),
  ppid: z.number().int(),
  payload: z.unknown(),
});
export type HookRequest = z.infer<typeof HookRequest>;

/** `<message id>-<offer id>`; plain token characters, so every client echoes it verbatim. */
export const OfferToken = z.string().regex(/^msg_[0-9a-f]{32}-[0-9a-z]{1,32}$/);
export type OfferToken = z.infer<typeof OfferToken>;

/** The token for one offer of a message. */
export const offerToken = (messageId: string, offer: string): OfferToken => `${messageId}-${offer}`;

/** The message an offer token is for. */
export const offeredMessage = (token: OfferToken): string => token.slice(0, token.indexOf("-"));

/**
 * What the hook client prints and exits with, verbatim; it knows no harness format.
 *
 * On the wire it is framed rather than JSON, so a client with no JSON parser (a std-only binary,
 * a `sh` + `curl` script) can read it byte for byte: `Content-Type` is `HOOK_REPLY_TYPE`,
 * `Content-Length` is set, `Bazhen-Exit-Code` carries `exitCode`, `Bazhen-Offered` the
 * comma-separated `offered` tokens, `Bazhen-Stdout-Bytes` the UTF-8 length of `stdout`, and the body
 * is `stdout` then `stderr`. A client fails open on anything else, or on a body over
 * `HOOK_REPLY_MAX_BYTES`.
 */
export const HookReply = z.object({
  exitCode: z.number().int().min(0).max(255),
  stdout: z.string(),
  stderr: z.string(),
  /**
   * One token per message this reply hands to the harness, which the client acks once it has
   * written: the message's id and this offer's own, so an ack names the offer it confirms and a
   * late one for an earlier offer of the same message confirms nothing.
   */
  offered: z.array(OfferToken),
});
export type HookReply = z.infer<typeof HookReply>;

export const HOOK_REPLY_TYPE = "application/vnd.bazhen.hook-reply";

/** Clients refuse a larger body, so the daemon never offers more mail than one reply holds. */
export const HOOK_REPLY_MAX_BYTES = 1 << 20;

export const HookAck = z.object({ agentId: Id("agent"), offered: z.array(OfferToken) });
export type HookAck = z.infer<typeof HookAck>;
