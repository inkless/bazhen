import { describe, expect, it } from "vitest";
import {
  type AnsweredBy,
  type Decision,
  type Receiver,
  answersIn,
  isOutdated,
  picksIn,
  recommendedIn,
  receiversOf,
} from "./answering.ts";
import { NO_ANSWER } from "../../subjects/page-answers.ts";

const decision = (number: number, question: string, ...labels: string[]): Decision => ({
  number,
  question,
  shown: `s${number}`,
  options: labels.map((label, n) => ({ label, why: null, recommended: n === 1 })),
});
const GO = decision(1, "Go?", "Yes", "No");
const WHEN = decision(2, "When?", "Now", "Later");
const WHO = decision(3, "Who?", "Ann", "Bo");
const ALL = [GO, WHEN, WHO];
const shownOf = (question: string) => ALL.find((one) => one.question === question)?.shown ?? "";

/** What is given and sent, each to its question: `given` to what the page asks now, unless it says to what. */
const by = (
  given: Record<string, readonly [pick: string | null, words: string, shown?: string]>,
  sent: Record<string, string> = {},
): AnsweredBy => ({
  given: new Map(
    Object.entries(given).map(([q, [pick, words, shown = shownOf(q)]]) => [
      q,
      { pick, words, shown },
    ]),
  ),
  sent: new Map(
    Object.entries(sent).map(([q, shown]) => [q, { ...NO_ANSWER, shown, to: "@LK-1", at: 1 }]),
  ),
});

describe("answersIn", () => {
  it("sends what is picked or written, and says which decisions stay open", () => {
    const { sending, open } = answersIn(ALL, by({ "Go?": ["No", ""], "Who?": [null, " Cy "] }));
    expect(sending).toEqual([
      { question: "Go?", shown: "s1", pick: "No", words: "" },
      { question: "Who?", shown: "s3", pick: null, words: " Cy " },
    ]);
    expect(open).toEqual(["s2"]);
  });

  it("counts neither a blank answer nor one to a question the page doesn't ask", () => {
    const { sending, open } = answersIn(ALL, by({ "Go?": [null, " \n"], "Gone?": ["Yes", ""] }));
    expect([sending, open]).toEqual([[], ["s1", "s2", "s3"]]);
  });

  it("calls a decision sent open no more, until it asks something else", () => {
    const sent = { "Go?": "s1", "When?": "another" };
    expect(answersIn(ALL, by({}, sent)).open).toEqual(["s2", "s3"]);
  });

  it("sends nothing of an answer to what a decision asked before, though it offers the same", () => {
    const { sending, open } = answersIn(ALL, by({ "Go?": ["Yes", "but soon", "before"] }));
    expect([sending, open]).toEqual([[], ["s1", "s2", "s3"]]);
  });
});

describe("isOutdated", () => {
  it("tells an answer to what a decision asked before", () => {
    const { given } = by({ "Go?": ["Yes", "", "before"], "When?": ["Now", ""] });
    expect(ALL.map((one) => isOutdated(one, given.get(one.question)))).toEqual([
      true,
      false,
      false,
    ]);
  });
});

describe("recommendedIn", () => {
  it("picks what is recommended wherever nothing is answered or sent", () => {
    const none: Decision = { ...decision(4, "Why?"), options: [] };
    const answers = by({ "Go?": ["Yes", ""] }, { "When?": "s2" });
    expect(recommendedIn([...ALL, none], answers)).toEqual([
      { question: "Who?", shown: "s3", pick: "Bo" },
    ]);
  });
});

describe("receiversOf", () => {
  const FLEET: readonly Receiver[] = [
    { id: "a", project: "p", state: "running" },
    { id: "b", project: "p", state: "lost" },
    { id: "c", project: "p", state: "closing" },
    { id: "d", project: "q", state: "running" },
  ];
  /** Those the answers may go to, and the usual one, with `on` on the page's task. */
  const to = (
    on: string[],
    project: string | null,
    chosen: string | null = null,
    areAll = true,
  ) => {
    const { all, usual } = receiversOf(FLEET, { ids: new Set(on), areAll }, project, chosen);
    return [all.map(({ id }) => id).join(""), usual?.id];
  };

  it("are the open agents on the page's task, else those of its project, else all", () => {
    expect([to(["a"], "p"), to([], "p"), to([], "q"), to([], null)]).toEqual([
      ["a", "a"],
      ["ab", undefined],
      ["d", undefined],
      ["abd", undefined],
    ]);
  });

  it("have a usual one only where it runs and is known to be the only one on the task", () => {
    const two = to(["a", "b"], "p");
    const ended = to(["b"], "p");
    const cutShort = to(["a"], "p", null, false);
    const notListed = to(["a", "z"], "p");
    expect([two, ended, cutShort, notListed].map(([, usual]) => usual)).toEqual([
      undefined,
      undefined,
      undefined,
      undefined,
    ]);
  });

  it("keep the chosen one while it is open, whoever is on the task by now", () => {
    expect([to(["a"], "p", "d")[0], to(["a"], "p", "c")[0]]).toEqual(["ad", "a"]);
  });
});

describe("what the page shows of the answers", () => {
  it("is the option picked, or that there are words alone, sent or not", () => {
    const answers = by({ "Go?": ["No", "but later"], "When?": [null, "in May"] }, { "Who?": "s3" });
    expect([...picksIn(ALL, answers)]).toEqual([
      [1, 2],
      [2, "words"],
      [3, "words"],
    ]);
  });

  it("is nothing for what was answered before it asked something else, or not at all", () => {
    const answers = by({ "Go?": ["No", "", "old"], "When?": [null, " "] }, { "Who?": "old" });
    expect([...picksIn(ALL, answers)]).toEqual([]);
  });

  it("is what was sent, where what is given since was given to something else", () => {
    const answers = by({ "Go?": ["No", "", "old"] }, { "Go?": "s1" });
    expect([...picksIn(ALL, answers)]).toEqual([[1, "words"]]);
  });
});
