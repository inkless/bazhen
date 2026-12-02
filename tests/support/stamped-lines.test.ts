import { once } from "node:events";
import { PassThrough } from "node:stream";
import { describe, expect, it } from "vitest";
import { readText, StampedLines } from "./stamped-lines.ts";

/** A splitter whose clock reads `t0`, `t1`, … in turn, and what it has written. */
function stamped() {
  const written: string[] = [];
  let tick = 0;
  const lines = new StampedLines(
    (text) => written.push(text),
    () => `t${tick++}`,
  );
  return { lines, written };
}

describe("StampedLines", () => {
  it("stamps each whole line with when it arrived", () => {
    const { lines, written } = stamped();
    lines.append("one\ntwo\n");
    lines.append("three\n");
    expect(written.join("")).toBe("t0 one\nt0 two\nt1 three\n");
  });

  it("holds a line cut across chunks until its end arrives, so no stamp lands inside it", () => {
    const { lines, written } = stamped();
    lines.append("the caller's pro");
    expect(written).toEqual([]);
    lines.append("cess wasn't read in time\nnext");
    expect(written.join("")).toBe("t0 the caller's process wasn't read in time\n");
  });

  it("writes a last line its process never ended, once", () => {
    const { lines, written } = stamped();
    lines.append("done\ncut sh");
    lines.end();
    lines.end();
    expect(written.join("")).toBe("t0 done\nt1 cut sh\n");
  });

  it("keeps a blank line, which the daemon printed too", () => {
    const { lines, written } = stamped();
    lines.append("a\n\nb\n");
    expect(written.join("")).toBe("t0 a\nt0 \nt0 b\n");
  });
});

describe("readText", () => {
  it("decodes a character cut between two chunks whole, and says when the stream ends", async () => {
    const stream = new PassThrough();
    const read: string[] = [];
    let ended = 0;
    readText(
      stream,
      (text) => read.push(text),
      () => (ended += 1),
    );
    const bytes = Buffer.from("café\n", "utf8");
    const cut = bytes.indexOf(0xc3) + 1;
    stream.write(bytes.subarray(0, cut));
    stream.end(bytes.subarray(cut));
    await once(stream, "end");
    expect(read.join("")).toBe("café\n");
    expect(ended).toBe(1);
  });
});
