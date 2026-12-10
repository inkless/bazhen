import { describe, expect, it } from "vitest";
import {
  AttentionCloseReason,
  HookAck,
  HookReply,
  SendMessageRequest,
  offerToken,
  offeredMessage,
} from "./mail.ts";
import { EVENTS } from "./gen/protocol.ts";

const MSG = "msg_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";

/** Why a message with `body` is refused; undefined for one taken. */
const refusal = (body: string) =>
  SendMessageRequest.safeParse({ idempotencyKey: "k", body }).error?.issues[0]?.message;

describe("mail and attention schemas", () => {
  it("names an offer by its message and its own id, and reads the message back", () => {
    const token = offerToken(MSG, "ab12x");
    expect([token, offeredMessage(token)]).toEqual([`${MSG}-ab12x`, MSG]);
    expect(
      HookAck.safeParse({ agentId: "agent_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d", offered: [token] })
        .success,
    ).toBe(true);
  });

  it("refuses an ack that names a message but not which offer of it", () => {
    expect(
      HookAck.safeParse({ agentId: "agent_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d", offered: [MSG] })
        .success,
    ).toBe(false);
  });

  it("refuses an empty message", () => {
    expect(SendMessageRequest.safeParse({ idempotencyKey: "k", body: "" }).success).toBe(false);
  });

  it("takes a message's newlines and tabs, and refuses its other controls and invisible text", () => {
    const rule =
      "a message can't hold control characters but newline and tab (so no carriage return or " +
      "escape sequence), or invisible characters";
    const unsafe = ["a\u0007b", "a\rb", "\u001b[1mbold", "a\u202eb", "a\u200bb", "a\u{e0041}b"];
    expect([refusal("line\n\tline"), ...unsafe.map(refusal)]).toEqual([
      undefined,
      ...unsafe.map(() => rule),
    ]);
  });

  it("refuses an exit code a process can't have", () => {
    expect(
      HookReply.safeParse({ exitCode: 256, stdout: "", stderr: "", offered: [] }).success,
    ).toBe(false);
  });

  it("still reads an item opened before kinds, and refuses a kind it doesn't know", () => {
    const opened = EVENTS["attention.opened"].payload;
    const before = {
      agentId: "agent_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d",
      summary: "Bash",
      toolUseId: null,
      mainAgent: true,
    };
    expect([
      opened.safeParse(before).success,
      opened.safeParse({ ...before, kind: "nudge" }).success,
    ]).toEqual([true, false]);
  });

  it("records an answer as answered, never as a plain close", () => {
    const closed = EVENTS["attention.closed"].payload;
    expect([
      AttentionCloseReason.safeParse("answered").success,
      closed.safeParse({ reason: "answered" }).success,
    ]).toEqual([true, false]);
  });
});
