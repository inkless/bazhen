import { describe, expect, it } from "vitest";
import { HOOK_REPLY_TYPE } from "./gen/constants.ts";
import { frameHookReply } from "./hook.ts";

describe("frameHookReply", () => {
  it("counts stdout in UTF-8 bytes and puts it before stderr", () => {
    const { headers, body } = frameHookReply({
      exitCode: 2,
      stdout: "日本",
      stderr: "x",
      offered: ["msg_a", "msg_b"],
    });
    expect(headers).toEqual({
      "content-type": HOOK_REPLY_TYPE,
      "content-length": "7",
      "bazhen-exit-code": "2",
      "bazhen-offered": "msg_a,msg_b",
      "bazhen-stdout-bytes": "6",
    });
    expect(new TextDecoder().decode(body)).toBe("日本x");
  });
});
