import { describe, expect, it } from "vitest";
import {
  type Decision,
  type Receiver,
  answersIn,
  closedBy,
  isOutdated,
  knownBy,
  picksIn,
  recommendedIn,
  receiversOf,
} from "./answering.ts";
import { NO_ANSWER, type PageAnswers } from "../../subjects/page-answers.ts";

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
): PageAnswers => ({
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
    askers: string[] = [],
  ) => {
    const who = { ids: new Set(on), areAll };
    const { all, usual } = receiversOf(FLEET, who, project, chosen, askers);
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

describe("receiversOf a page that agents asked about", () => {
  const FLEET: readonly Receiver[] = [
    { id: "a", project: "p", state: "running" },
    { id: "b", project: "p", state: "running" },
    { id: "d", project: "q", state: "running" },
    { id: "e", project: "p", state: "lost" },
  ];
  const usualOf = (on: string[] | null, askers: string[]) => {
    const who = { ids: new Set(on), areAll: true };
    const { all, usual } = receiversOf(FLEET, who, "p", null, askers, on !== null);
    return [all.map(({ id }) => id).join(""), usual?.id];
  };

  it("have the one that asked as the usual one while it runs, on the page's task or where it is of none", () => {
    expect([usualOf(["a", "b"], ["b"]), usualOf(null, ["d"]), usualOf(null, ["e"])]).toEqual([
      ["ab", "b"],
      ["abde", "d"],
      ["abe", undefined],
    ]);
  });

  it("have one with another task, or several, among them alone", () => {
    expect([usualOf(["a"], ["d"]), usualOf(["a", "b"], ["a", "b"])]).toEqual([
      ["ad", "a"],
      ["ab", undefined],
    ]);
  });
});

/** An open question of the agent "a" about the page, with `answered` since. */
const question = (id: string, ...answered: string[]) => ({
  attentionId: id,
  agentId: "a",
  answered,
});

/** What a page asks that is `asked` about. */
const asking = (...asked: ReturnType<typeof question>[]) => ({
  decisions: ALL,
  mistakes: [],
  asked,
});

describe("what is answered of a page that agents asked about", () => {
  it("is what this browser sent, where nobody asked", () => {
    const answers = by({}, { "Go?": "s1" });
    expect(knownBy(answers, asking(), 9)).toBe(answers);
  });

  it("is what counts for the question, wherever it was sent from", () => {
    const known = knownBy(by({}, { "Go?": "s1" }), asking(question("q", "s1", "s2")), 9);
    expect(answersIn(ALL, known).open).toEqual(["s3"]);
    expect([known.sent.get("Go?")?.to, known.sent.get("When?")?.to]).toEqual(["@LK-1", null]);
  });

  it("is open again for one that asks after it was sent, but not before that is read", () => {
    const answers = by({}, { "Go?": "s1" });
    const openAt = (at: number) => answersIn(ALL, knownBy(answers, asking(question("q")), at)).open;
    expect([openAt(1), openAt(2)]).toEqual([
      ["s2", "s3"],
      ["s1", "s2", "s3"],
    ]);
  });

  it("is open while it is for any of several", () => {
    const known = knownBy(by({}), asking(question("q", "s1", "s2"), question("r", "s2")), 9);
    expect(answersIn(ALL, known).open).toEqual(["s1", "s3"]);
  });

  it("closes each question whose decisions all have an answer then", () => {
    const [one, two] = [question("q", "s1", "s2"), question("r", "s1")];
    const { sending } = answersIn(ALL, by({ "Who?": ["Bo", ""] }));
    const wrong = { number: 4, question: null, says: "it has no answers" };
    expect(closedBy(asking(one, two), sending)).toEqual([one]);
    expect(closedBy({ ...asking(one), mistakes: [wrong] }, sending)).toEqual([]);
    expect(closedBy({ ...asking(one), decisions: [] }, sending)).toEqual([]);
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
