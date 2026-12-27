import { Terminal } from "@xterm/headless";
import { describe, expect, it } from "vitest";
import { addressesAt } from "./find-links.ts";

/** A terminal `cols` columns wide that was written `vt`. */
async function written(vt: string, cols = 40) {
  const term = new Terminal({ cols, rows: 12, scrollback: 100, allowProposedApi: true });
  await new Promise<void>((done) => term.write(vt, done));
  return term.buffer.active;
}

/** The addresses found from each of the first `rows` rows of a terminal that was written `vt`. */
async function found(vt: string, { cols = 40, rows = 1 } = {}) {
  const buffer = await written(vt, cols);
  return Array.from({ length: rows }, (_, y) =>
    addressesAt(buffer, y).map(({ address }) => address),
  );
}

const A = "https://a.example/x";

/** As a program prints text that it breaks into rows itself. */
const rowsOf = (...rows: string[]) => rows.join("\r\n");

describe("the addresses in a terminal's text", () => {
  it.each([
    [`see ${A}.`, [A]],
    [`(${A}), "${A}"; '${A}' <${A}> **${A}** \`${A}\``, [A, A, A, A, A, A]],
    [`${A}, ${A}?a=1&b=[2]#c! ${A}/?`, [A, `${A}?a=1&b=[2]#c`, `${A}/`]],
    [`${A}/Foo_(bar) (in ${A}/Foo_(bar)).`, [`${A}/Foo_(bar)`, `${A}/Foo_(bar)`]],
    [`[${A}](${A}/y) [${A}]`, [A, `${A}/y`, A]],
    [`${A},${A} href='${A}'>`, [A, A, A]],
    [`${A}/路径，然后 ${A}。`, [`${A}/路径`, A]],
    [`HTTP://A.example:80/ git+${A}`, ["HTTP://A.example:80/", A]],
    [`http://[::1]:7900/a`, ["http://[::1]:7900/a"]],
    [`│${A}│ ${A}…`, [A, A]],
  ])("end where the address does in %s", async (text, addresses) => {
    expect(await found(text, { cols: 200 })).toEqual([addresses]);
  });

  it("are http and https alone", async () => {
    const text =
      "file:///etc/passwd javascript:alert(1) ftp://a.example mailto:a@a.example a.example http://";
    expect(await found(text, { cols: 200 })).toEqual([[]]);
  });

  it("are by the cells they are in, a wide character taking two", async () => {
    const buffer = await written(`界 ${A}/界 ${A}`, 80);
    expect(addressesAt(buffer, 0)).toEqual([
      { address: `${A}/界`, start: { x: 4, y: 1 }, end: { x: 25, y: 1 } },
      { address: A, start: { x: 27, y: 1 }, end: { x: 45, y: 1 } },
    ]);
  });

  const LONG = `${A}/${"0123456789".repeat(7)}`;

  it("are whole from each row the terminal wrapped them over, and from no other", async () => {
    const buffer = await written(`${"-".repeat(30)} ${LONG} end\r\nnext ${A}`);
    const whole = [{ address: LONG, start: { x: 32, y: 1 }, end: { x: 1, y: 4 } }];
    expect([0, 1, 2, 3].map((y) => addressesAt(buffer, y))).toEqual([whole, whole, whole, whole]);
    expect(addressesAt(buffer, 4).map(({ address }) => address)).toEqual([A]);
  });

  it("don't run on into the next word where a row wrapped at a space", async () => {
    const spaceAt = (col: number) => `${"-".repeat(col - A.length - 1)} ${A} and`;
    // The last cell of the first row, and the first of the second.
    expect(await found(spaceAt(39), { rows: 2 })).toEqual([[A], []]);
    expect(await found(spaceAt(40), { rows: 2 })).toEqual([[A], []]);
  });

  it("go on where a wide character didn't fit at the end of a row", async () => {
    expect(await found(`${"-".repeat(18)} ${A}/界界`, { rows: 2 })).toEqual([
      [`${A}/界界`],
      [`${A}/界界`],
    ]);
  });

  it("are whole where the program broke them itself, under an indent", async () => {
    const text = rowsOf(
      `* ${LONG.slice(0, 38)}`,
      `  ${LONG.slice(38, 76)}`,
      `  ${LONG.slice(76)}). More`,
    );
    expect(await found(text, { rows: 3 })).toEqual([[LONG], [LONG], [LONG]]);
  });

  it("are whole where the program broke them a few columns before the edge", async () => {
    const text = rowsOf(LONG.slice(0, 37), LONG.slice(37, 74), LONG.slice(74));
    expect(await found(text, { rows: 3 })).toEqual([[LONG], [LONG], [LONG]]);
  });

  it("don't take the next row's word where that would have been broken for no reason", async () => {
    const atEdge = `${"-".repeat(20)} ${A}`;
    expect(await found(rowsOf(atEdge, "and more"), { rows: 2 })).toEqual([[A], []]);
    expect(await found(rowsOf(`${"-".repeat(10)} ${A}`, "0123456789".repeat(4)))).toEqual([[A]]);
  });

  it("don't take another address on the next row", async () => {
    const full = LONG.slice(0, 40);
    expect(await found(rowsOf(full, A), { rows: 2 })).toEqual([[full], [A]]);
  });

  it("are read for only so far where one word fills the terminal", async () => {
    const term = new Terminal({ cols: 40, rows: 12, scrollback: 9000, allowProposedApi: true });
    await new Promise<void>((done) => term.write(`${A}/${"a".repeat(300_000)}`, done));
    const [first] = addressesAt(term.buffer.active, 0);
    expect(first?.address.length).toBeLessThan(2200);
  });
});
