// The web terminal's committed font, as `make font-terminal` (`scripts/terminal-font.ts`) wrote it:
// the files its README records, byte for byte, and every glyph one cell wide. It reads the woff2
// tables with Node's brotli, so it needs neither the network nor fontTools.

import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import {
  FONT_DIR,
  NOTICE,
  offCell,
  readme,
  recorded,
  SHIPPED_NOTICE,
  SYMBOLS_FILE,
  TEXT_FACES,
  textFile,
} from "./terminal-font.ts";
import { readWoff2, sha256 } from "./woff2.ts";

describe("the committed terminal font", () => {
  const text = readFileSync(join(FONT_DIR, "README.md"), "utf8");
  const files = recorded(text);

  it("records each face the script cuts, and no other font file is committed beside them", () => {
    const cut = [...TEXT_FACES.map(textFile), SYMBOLS_FILE];
    const present = readdirSync(FONT_DIR).filter((name) => name.endsWith(".woff2"));
    expect([files.map((f) => f.name).toSorted(), present.toSorted()]).toEqual([
      cut.toSorted(),
      cut.toSorted(),
    ]);
  });

  it("has the README the script writes for the files it records", () => {
    expect(text).toBe(readme(files));
  });

  it("is, byte for byte, what the script wrote: the size and sha256 its README records", () => {
    const actual = files.map(({ name }) => {
      const bytes = readFileSync(join(FONT_DIR, name));
      return { name, bytes: bytes.length, sha256: sha256(bytes) };
    });
    expect(actual).toEqual(files);
  });

  it("draws every glyph of every face, icons included, one cell wide: 600 of a 1000-unit em", () => {
    const faces = files.map(({ name }) => readFileSync(join(FONT_DIR, name)));
    expect(faces.map((face) => [readWoff2(face).unitsPerEm, offCell(face)])).toEqual(
      faces.map(() => [1000, []]),
    );
    expect(readWoff2(readFileSync(join(FONT_DIR, SYMBOLS_FILE))).advances).toHaveLength(10_611);
  });

  it("ships with the proof of concept's page the licence notice that sits beside the faces", () => {
    const beside = readFileSync(NOTICE, "utf8");
    expect(beside).toContain("SIL Open Font License");
    expect(readFileSync(SHIPPED_NOTICE, "utf8")).toBe(beside);
    // Control: another file beside the faces is not the notice.
    expect(text).not.toBe(beside);
  });
});
