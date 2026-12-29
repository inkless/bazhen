import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterEach, beforeEach, expect, it } from "vitest";
import { checkGrammars, copiedLicences, packageLicence } from "./page-licences.ts";

let scratch = "";
beforeEach(() => {
  scratch = mkdtempSync(join(tmpdir(), "page-licences-"));
});
afterEach(() => rmSync(scratch, { recursive: true, force: true }));

function put(file: string, text: string): void {
  mkdirSync(join(scratch, file, ".."), { recursive: true });
  writeFileSync(join(scratch, file), text);
}

const said = () => packageLicence(scratch).catch((error: unknown) => String(error));

const made = (licence: string | undefined) =>
  JSON.stringify({ name: "a", version: "1.2.3", license: licence });

it("gives a package's name, licence and every text it brings", async () => {
  put("package.json", made("MIT"));
  put("LICENSE.md", "the licence\n");
  put("NOTICE", "the notice\n");
  put("licenses.js", "not a licence");
  expect(await packageLicence(scratch)).toBe("a 1.2.3 (MIT)\n\nthe licence\n\n\nthe notice");
});

it("gives the notices of others' work that a package holds", async () => {
  put("package.json", made("MIT"));
  put("LICENSE", "the licence\n");
  put("THIRD_PARTY_NOTICES", "another's\n");
  expect(await packageLicence(scratch)).toBe("a 1.2.3 (MIT)\n\nthe licence\n\n\nanother's");
});

it("stops at a package whose licence isn't allowed, or that names none", async () => {
  put("package.json", made("GPL-3.0-only"));
  expect(await said()).toContain("a 1.2.3 is under GPL-3.0-only, which");
  put("package.json", made(undefined));
  expect(await said()).toContain("a 1.2.3 names no licence");
});

it("gives the licences of the icons and of each theme, and stops at a theme with none", async () => {
  put("design/icons/LICENSE", "icons'");
  put("design/tokens/themes/one/LICENSE", "one's");
  put("design/tokens/themes/two/NOTICE", "two's");
  const texts = await copiedLicences(scratch);
  expect(texts).toEqual([
    "The icons (design/icons)\n\nicons'",
    "The colours of one (design/tokens/themes/one)\n\none's",
    "The colours of two (design/tokens/themes/two)\n\ntwo's",
  ]);
  put("design/tokens/themes/three/README.md", "none");
  await expect(copiedLicences(scratch)).rejects.toThrow("design/tokens/themes/three has neither");
});

it("stops when Shiki's grammars aren't those whose licences we have", () => {
  const shikis = fileURLToPath(
    new URL("../apps/web/node_modules/@shikijs/langs/dist/rust.mjs", import.meta.url),
  );
  expect(() => checkGrammars(new Map([["rust", shikis]]))).not.toThrow();
  put("rust.mjs", readFileSync(shikis, "utf8").replace("source.rust", "source.rust2"));
  expect(() => checkGrammars(new Map([["rust", join(scratch, "rust.mjs")]]))).toThrow(
    /^Shiki's rust isn't tm-grammars'.* move tm-grammars to the version our Shiki was built from/,
  );
});
