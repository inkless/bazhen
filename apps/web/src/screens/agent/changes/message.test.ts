import { SendMessageRequest } from "@bazhen/protocol/web";
import { describe, expect, it } from "vitest";
import { type Sent, messageOf } from "./message.ts";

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
    expect(messageOf([sent(), other])).toBe(
      `The person wrote these comments on your changes, in Bazhen. Please act on them.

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
    expect(messageOf([sent({ repository: "lark" })])).toContain("lark: src/step.rs, line 43\n");
  });

  it("spells out what nobody sees, and so holds what mail may", () => {
    const quote = ["+a\u001B[201~\rb", "+\u200Bb\u{E0041}\t\uD800", "+c\r"];
    const body = messageOf([sent({ at: { path: "a\u202E.ts", quote }, text: "Why\u0003?" })]);
    expect([
      body,
      SendMessageRequest.safeParse({ body, idempotencyKey: "a-key-of-a-send" }).success,
    ]).toEqual([
      `The person wrote these comments on your changes, in Bazhen. Please act on them.

a\\u{202e}.ts, line 43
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
    expect(messageOf([sent({ at: { path: "a.md", quote } })])).toContain(
      "\n`````diff\n+```ts\n+````\n text\n`````\nSay",
    );
  });
});
