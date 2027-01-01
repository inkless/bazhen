import { expect, it } from "vitest";
import { isNamed } from "./signed-files.ts";

const LINES = (name: string) =>
  `Executable=/x/Bazhen.dmg\nAuthority=Developer ID Application: ${name} (MADEUP4242)\nAuthority=Apple Root CA\n`;
const named = (log: string, name = "Zoë A Quarry-Stone") => isNamed(log, LINES(name));

it("hears whoever a certificate is for, however the log writes them", () => {
  const logs = [
    "signed by Zoë A Quarry-Stone.",
    "ZOE A QUARRY-STONE",
    "/CN=Stone, Z.",
    "the team madeup4242",
    `x${Buffer.from("Zoë A Quarry-Stone").toString("base64")}x`,
  ];
  expect(logs.filter((log) => !named(log))).toEqual([]);
});

it("takes no other word for a part of the name", () => {
  expect(named("Apple said yes to the app. A zoo, a milestone, and zoé.")).toBe(false);
  expect(named("ends on May 3 2027", "May Li")).toBe(false);
});

it("refuses to look for nobody", () => {
  expect(() => isNamed("", "Signature=adhoc\n")).toThrow("isn't signed by a Developer ID");
});
