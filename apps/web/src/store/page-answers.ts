import type { Client } from "../client/client.ts";
import { type KeptStorage, type StorageEvents, createKept } from "./kept.ts";

/** What a person answers one decision of a page with. */
export interface PageAnswer {
  /** The label of the answer picked, or null. */
  readonly pick: string | null;
  readonly words: string;
  /** What stood for the decision as it was answered: with another, the answer may mean another thing. */
  readonly shown: string;
}

/**
 * An answer that was sent, its words no further than `MOST_SENT`, and what it was sent to. Of one sent
 * from elsewhere it isn't known what it was, nor to whom it went, nor when.
 */
export interface SentAnswer extends PageAnswer {
  /** The agent's label. */
  readonly to: string | null;
  /** When, in milliseconds. */
  readonly at: number | null;
}

/** The answers to one page's decisions, each by its question. */
export interface PageAnswers {
  readonly given: ReadonlyMap<string, PageAnswer>;
  readonly sent: ReadonlyMap<string, SentAnswer>;
}

export const NO_ANSWER: PageAnswer = { pick: null, words: "", shown: "" };
export const NO_ANSWERS: PageAnswers = { given: new Map(), sent: new Map() };

/** An answer on its way. */
export interface Sending extends PageAnswer {
  readonly question: string;
}

/** A decision that was answered, by what stood for it then. */
export type Answered = { readonly question: string; readonly shown: string };

/** The answers to pages' decisions, by a page's path in the notebook. */
export interface PageAnswersStore {
  readonly of: (page: string) => PageAnswers;
  /** Changes what `question` of `page` is answered with. */
  readonly give: (page: string, question: string, over: Partial<PageAnswer>) => void;
  /** `answers` were sent to the agent labelled `to`: what was changed since stays. */
  readonly land: (page: string, answers: readonly Sending[], to: string, at: number) => void;
  /** Each of `answered` was, from elsewhere: that is known from then on. */
  readonly note: (page: string, answered: readonly Answered[]) => void;
  /** Whether the page's, if any, are stored. */
  readonly isKept: (page: string) => boolean;
  readonly watch: (wake: () => void) => () => void;
}

export const PAGE_ANSWERS_KEY = "bazhen.page-answers";

/** The most pages of which it is kept what was sent. */
export const MOST_PAGES = 50;

/** The most characters kept of the words of an answer once it is sent: enough to know it by. */
export const MOST_SENT = 400;

const part = (value: unknown, name: string): unknown => Reflect.get(Object(value), name);
const isText = (value: unknown): value is string => typeof value === "string";
const isAnswer = (value: unknown): value is PageAnswer =>
  (part(value, "pick") === null || isText(part(value, "pick"))) &&
  ["words", "shown"].every((name) => isText(part(value, name)));
const isSent = (value: unknown): value is SentAnswer =>
  isAnswer(value) &&
  (part(value, "to") === null || isText(part(value, "to"))) &&
  (part(value, "at") === null || Number.isFinite(part(value, "at")));

/** The pairs of `value` whose first is a text and whose second `is` what it should be. */
function pairsOf<T>(value: unknown, is: (one: unknown) => one is T): ReadonlyMap<string, T> {
  const pairs: readonly unknown[] = Array.isArray(value) ? value : [];
  return new Map(
    pairs.flatMap((pair) => {
      const [question, one] = Array.isArray(pair) ? (pair as readonly unknown[]) : [];
      return isText(question) && is(one) ? [[question, one] as const] : [];
    }),
  );
}

const isNone = ({ given, sent }: PageAnswers) => given.size === 0 && sent.size === 0;
const isBlank = ({ pick, words }: PageAnswer) => pick === null && words === "";

function parsed(stored: string | null): ReadonlyMap<string, PageAnswers> {
  let value: unknown = null;
  try {
    value = JSON.parse(stored ?? "null");
  } catch {
    // None of it.
  }
  const read = Object.entries(Object(value)).map(([page, kept]): [string, PageAnswers] => [
    page,
    { given: pairsOf(part(kept, "given"), isAnswer), sent: pairsOf(part(kept, "sent"), isSent) },
  ]);
  return new Map(read.filter(([, kept]) => !isNone(kept)));
}

/** As lists of pairs, as a question may be called what an object already has. */
const written = (all: ReadonlyMap<string, PageAnswers>) =>
  JSON.stringify(
    Object.fromEntries(
      [...all].map(([page, { given, sent }]) => [page, { given: [...given], sent: [...sent] }]),
    ),
  );

/** One for the whole app, so that answers outlive the page they are given beside. */
export function createPageAnswers(
  storage: KeptStorage,
  events: StorageEvents,
  client: Pick<Client, "onUnpaired">,
): PageAnswersStore {
  const kept = createKept(
    { key: PAGE_ANSWERS_KEY, none: NO_ANSWERS, isNone, parse: parsed, write: written },
    storage,
    events,
    client,
  );
  /** Drops what was sent long ago, but nothing of `page`, which was changed just now. */
  const trim = (page: string) => {
    const sentOnly = kept.ids().filter((one) => one !== page && kept.of(one).given.size === 0);
    const over = Math.max(0, kept.ids().length - MOST_PAGES);
    for (const old of sentOnly.slice(0, over)) kept.change(old, () => NO_ANSWERS);
  };
  return {
    of: kept.of,
    give: (page, question, over) =>
      kept.change(page, ({ given, sent }) => {
        const next = new Map(given);
        const now = { ...(given.get(question) ?? NO_ANSWER), ...over };
        if (isBlank(now)) next.delete(question);
        else next.set(question, now);
        return { given: next, sent };
      }),
    land: (page, answers, to, at) => {
      kept.change(page, (was) => {
        const given = new Map(was.given);
        const sent = new Map(was.sent);
        for (const { question, shown, pick, words } of answers) {
          const now = given.get(question);
          const isSame = now?.pick === pick && now.words === words && now.shown === shown;
          if (isSame) given.delete(question);
          const start = Array.from(words.trim()).slice(0, MOST_SENT).join("");
          sent.set(question, { shown, pick, words: start, to, at });
        }
        return { given, sent };
      });
      trim(page);
    },
    note: (page, answered) => {
      kept.change(page, ({ given, sent }) => {
        const next = new Map(sent);
        for (const { question, shown } of answered) {
          next.set(question, { ...NO_ANSWER, shown, to: null, at: null });
        }
        return { given, sent: next };
      });
      trim(page);
    },
    isKept: kept.isKept,
    watch: kept.watch,
  };
}
