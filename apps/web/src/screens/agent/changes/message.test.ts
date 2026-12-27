import { SendMessageRequest } from "@bazhen/protocol/web";
import { describe, expect, it } from "vitest";
import { type Sent, messageOf, wholeOf } from "./message.ts";

const lines = (first: number, last = first): Sent["lines"] => ({
  first: { side: "additions", line: first },
  last: { side: "additions", line: last },
});
const sent = (over: Partial<Sent> = {}): Sent => ({
  lines: lines(43),
  at: { path: "src/step.rs", quote: ["+    let base = self.base;"] },
  text: "Say which file.",
  repository: null,
  ...over,
});

describe("messageOf", () => {
  it("says every comment after its lines, in one message", () => {
    const other = sent({
      lines: lines(12, 13),
      at: { path: "docs/merging.md", quote: ["-It goes on.", "+It stops."] },
      text: " Then what?\nTell them.\n",
    });
    expect(wholeOf(messageOf([sent(), other]))).toBe(
      `Please act on my comments on your changes.

src/step.rs, line 43
\`\`\`diff
+    let base = self.base;
\`\`\`
Say which file.

docs/merging.md, lines 12 to 13
\`\`\`diff
-It goes on.
+It stops.
\`\`\`
Then what?
Tell them.`,
    );
  });

  it("names the repository where there are several", () => {
    const { rest } = messageOf([sent({ repository: "lark" })]);
    expect(rest).toContain("lark: src/step.rs, line 43\n");
  });

  it("spells out what nobody sees, and so holds what mail may", () => {
    const quote = ["+a\u001B[201~\rb", "+\u200Bb\u{E0041}\t\uD800", "+c\r"];
    const message = messageOf([sent({ at: { path: "a\u202E.ts", quote }, text: "Why\u0003?" })]);
    const body = wholeOf(message);
    expect([
      message.rest,
      SendMessageRequest.safeParse({ body, idempotencyKey: "a-key-of-a-send" }).success,
    ]).toEqual([
      `a\\u{202e}.ts, line 43
\`\`\`diff
+a\\u{1b}[201~\\u{d}b
+\\u{200b}b\\u{e0041}\t\\u{d800}
+c
\`\`\`
Why\\u{3}?`,
      true,
    ]);
  });

  it("quotes a fence in a longer one", () => {
    const quote = ["+```ts", "+````", " text"];
    const { rest } = messageOf([sent({ at: { path: "a.md", quote } })]);
    expect(rest).toContain("\n`````diff\n+```ts\n+````\n text\n`````\nSay");
  });
});
