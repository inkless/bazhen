import { createHash } from "node:crypto";
import { describe, expect, it } from "vitest";
import { agentStream, sgrStream } from "./agent-stream.ts";

const sha256 = (text: string) => createHash("sha256").update(text).digest("hex");

describe("agentStream and sgrStream", () => {
  // The same digests as crates/bazhen-tools/src/bin/bench-engine/stream.rs: the engine's bench
  // replays Rust's streams, and soak and the holder's contract tests replay these.
  it("make the same streams as the Rust, byte for byte", () => {
    const digests = [1, 50, 10_050].map((n) => [n, sha256(agentStream(n)), sha256(sgrStream(n))]);
    expect(digests).toEqual([
      [
        1,
        "a46fd861fbf99d5842cbc3f2074afb796a726f0307789dd30544125f4c9cbc29",
        "2171f62857cd885a5ab8cee20f6cc9991a40a2626d6aafa010e28202387e2e54",
      ],
      [
        50,
        "99db326fa1913f10f49401bbfdf2d766ca5f6aaab2058bf5ed5431996d2d8d57",
        "a512ab863c8fede20f352937ef48a636d359cc3362487d66e6346192785ae0ec",
      ],
      [
        10_050,
        "b8a0dc6cedab8376efb0efc4552cef978fc82c1b4ce64e91d1ba2114f1c8e5e7",
        "80da66c1361319ed7ebc91018cc465ce701bd99ecc48b1d2a1ef7f5881bc7d87",
      ],
    ]);
  });
});
