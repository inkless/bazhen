import { expect, it } from "vitest";
import { asText, cratesIn, listed } from "./licences.ts";

it("reads the crates of a program, each once, without this repository's own", () => {
  const tree = [
    "bazhen v0.1.0-dev (/r/crates/bazhen)",
    "serde v1.0.2",
    "serde_derive v1.0.2 (proc-macro)",
    "bazhen-pid v0.1.0 (/r/crates/bazhen-pid)",
    "serde v1.0.2",
    "a v2.0.0+up.1",
    "",
  ].join("\n");
  expect(cratesIn(tree)).toEqual(["serde 1.0.2", "serde_derive 1.0.2", "a 2.0.0+up.1"]);
});

it("gives a text once, under all it is for", () => {
  const licences = listed([
    { name: "b 1.0.0 (MIT)", texts: ["MIT\n", "Apache"] },
    { name: "a 1.0.0 (Apache-2.0)", texts: ["Apache\n"] },
  ]);
  expect(licences.split(`\n\n${"-".repeat(80)}\n\n`)).toEqual([
    "b 1.0.0 (MIT)\n\nMIT",
    "b 1.0.0 (MIT)\na 1.0.0 (Apache-2.0)\n\nApache",
  ]);
});

it("reads a page of HTML as its text", () => {
  const page =
    "<html><head><style>p { a: b }</style></head><h1>Rust</h1>\n<p>&copy; A &lt;a@b&gt; &amp; B</p></html>";
  expect(asText(page)).toBe("Rust\n© A <a@b> & B");
});
