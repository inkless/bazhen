// The standards corpus (standards/corpus/), each case run through the TS check and held to the
// findings it records: one test per case, titled by its name, so falsify can judge each one. The
// runner's own faults are tested in standards-corpus.faults.test.ts, so no title here is anything
// but a case's name.

import { expect, it, onTestFailed } from "vitest";
import type { CorpusCase } from "./standards-corpus-cases.ts";
import { findingsOf, loadCorpus, staleUses } from "./standards-corpus.ts";

const { cases, rules } = loadCorpus();

/** What a failing case should say beside its diff: the live lists it reads, if any. */
const readsLists = (c: CorpusCase) =>
  c.uses.length === 0
    ? `${c.name} reads no live list.`
    : `${c.name} reads the live lists ${c.uses.join(", ")}: a change to them may be why.`;

// Top level and titled by the name alone: falsify knows each case as this file's test of that name.
it.each(cases.map((c) => [c.name, c] as const))("%s", (_, c) => {
  onTestFailed(() => console.error(readsLists(c)));
  expect({ findings: findingsOf(c, rules), staleLists: staleUses(c) }).toEqual({
    findings: c.findings,
    staleLists: [],
  });
});
