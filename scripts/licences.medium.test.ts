// What a release says of the crates in its programs, by this repository's own lockfile: a crate that
// brings no licence text shows here, on the pull request that adds it.
import { expect, it } from "vitest";
import { crateLicences, rustLicences, SYSTEMS } from "./licences.ts";

it.each(SYSTEMS)("has a text for every crate in the programs for %s", (system) => {
  const crates = crateLicences(system);
  expect(crates.length).toBeGreaterThan(50);
  expect(crates.filter(({ texts }) => texts.length === 0)).toEqual([]);
  const graviola = crates.find(({ name }) => name.startsWith("graviola "));
  expect(graviola?.texts[0]).toMatch(/^Graviola is distributed under/);
});

it("stops at a crate that brings no text, and at a new version of one whose text is kept", () => {
  expect(() => crateLicences("x86_64-unknown-linux-gnu", {})).toThrow(
    /^graviola \S+ brings no licence text/,
  );
  const older = { "graviola 0.3.4": "licences/graviola/LICENSE" };
  expect(() => crateLicences("x86_64-unknown-linux-gnu", older)).toThrow(/^graviola \S+ brings no/);
});

it("gives what the toolchain says of Rust's own library as text", () => {
  const text = rustLicences();
  expect(text).toMatch(/^Copyright notices for The Rust Standard Library\n\nTable of Contents\n/);
  expect(text).toContain('\nTHE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF');
  expect(text).toMatch(/\bDEALINGS IN THE SOFTWARE\.$/);
  expect(text.match(/<\/\w+>|&#?\w+;/g)).toBeNull();
});
