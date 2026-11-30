import { HOOK_REPLY_TYPE } from "./gen/constants.ts";
import type { HookReply } from "./gen/protocol.ts";

/** A reply as `HookReply` documents its framing: the headers, and stdout then stderr. */
export function frameHookReply(reply: HookReply): {
  headers: Record<string, string>;
  body: Uint8Array<ArrayBuffer>;
} {
  const encoder = new TextEncoder();
  const stdout = encoder.encode(reply.stdout);
  const stderr = encoder.encode(reply.stderr);
  const body = new Uint8Array(stdout.length + stderr.length);
  body.set(stdout);
  body.set(stderr, stdout.length);
  return {
    headers: {
      "content-type": HOOK_REPLY_TYPE,
      "content-length": String(body.length),
      "bazhen-exit-code": String(reply.exitCode),
      "bazhen-offered": reply.offered.join(","),
      "bazhen-stdout-bytes": String(stdout.length),
    },
    body,
  };
}
