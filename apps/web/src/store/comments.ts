import type { Client } from "../client/client.ts";
import { ProblemError } from "../client/http.ts";

/** A line of a file's diff: old and new lines are numbered apart. An unchanged one is new. */
export interface LinePlace {
  readonly side: "deletions" | "additions";
  readonly line: number;
}

/** Lines of a changed file as they were when they were picked, which finds them again later. */
export interface Quoted {
  /** The folder of the file's repository. */
  readonly repository: string;
  readonly path: string;
  readonly first: LinePlace;
  readonly last: LinePlace;
  /** Each line after its mark in the diff: "+", "-" or a space. */
  readonly quote: readonly string[];
  /** The few lines around them, each with its mark, in the diff's order. */
  readonly before: readonly string[];
  readonly after: readonly string[];
  /** Which it is, from 0, of the places in the diff that say all of this. */
  readonly alike: { readonly nth: number; readonly of: number };
}

export interface Comment {
  /** Its own among its agent's. */
  readonly id: number;
  readonly at: Quoted;
  readonly text: string;
}

/** The comment being written. */
export interface CommentDraft {
  readonly at: Quoted;
  readonly text: string;
  /** The comment it will replace, or null for a new one. */
  readonly editing: number | null;
}

/** What a person has to say to one agent on its changes, and hasn't sent. */
export interface AgentComments {
  readonly comments: readonly Comment[];
  readonly draft: CommentDraft | null;
}

export const NO_COMMENTS: AgentComments = { comments: [], draft: null };

/**
 * The comments on each agent's changes, by its id. This device keeps them until they are sent or
 * removed, or the daemon refuses this browser.
 */
export interface CommentsStore {
  /** The same object until one of the agent's changes. */
  readonly of: (agentId: string) => AgentComments;
  /** Starts a comment on `at`. Words already in the field are kept as a comment. */
  readonly open: (agentId: string, at: Quoted) => void;
  /** Puts the comment being written on other lines. */
  readonly move: (agentId: string, at: Quoted) => void;
  readonly edit: (agentId: string, id: number) => void;
  readonly write: (agentId: string, text: string) => void;
  /** Gathers the comment being written, unless it is blank. */
  readonly add: (agentId: string) => void;
  readonly cancel: (agentId: string) => void;
  readonly remove: (agentId: string, id: number) => void;
  /** Takes out those of `sent` whose words are still as they were sent. */
  readonly take: (agentId: string, sent: readonly Comment[]) => void;
  /** The agents with comments, or with one being written. */
  readonly agents: () => readonly string[];
  /** Drops all of an agent that is no more. */
  readonly forget: (agentId: string) => void;
  /** Puts each comment, and the one being written, on the lines that `to` gives for its own. */
  readonly follow: (agentId: string, to: (at: Quoted) => Quoted) => void;
  /** Whether the agent's, if any, are stored: they aren't where the device has no room for them. */
  readonly isKept: (agentId: string) => boolean;
  /** Calls `wake` on each change, until the returned stop. */
  readonly watch: (wake: () => void) => () => void;
}

/** Where they are kept: the host's storage, of which this layer sees no more than this. */
interface CommentStorage {
  readonly read: (key: string) => string | null;
  readonly write: (key: string, value: string | null) => void;
}

/** Tells of what another tab stores. */
interface StorageEvents {
  readonly addEventListener: (
    type: "storage",
    listener: (event: { readonly key: string | null }) => void,
  ) => void;
}

export const COMMENTS_KEY = "bazhen.comments";

const part = (value: unknown, name: string): unknown => Reflect.get(Object(value), name);

const isText = (value: unknown): value is string => typeof value === "string";
const isTexts = (value: unknown): value is readonly string[] =>
  Array.isArray(value) && value.every(isText);
const isPlace = (value: unknown): value is LinePlace =>
  ["deletions", "additions"].includes(String(part(value, "side"))) &&
  Number.isInteger(part(value, "line"));

const isAlike = (value: unknown) =>
  ["nth", "of"].every((name) => Number.isInteger(part(value, name)));

const isQuoted = (value: unknown): value is Quoted =>
  ["repository", "path"].every((name) => isText(part(value, name))) &&
  ["first", "last"].every((name) => isPlace(part(value, name))) &&
  ["quote", "before", "after"].every((name) => isTexts(part(value, name))) &&
  isAlike(part(value, "alike"));

const isWritten = (value: unknown) => isQuoted(part(value, "at")) && isText(part(value, "text"));
const isComment = (value: unknown): value is Comment =>
  isWritten(value) && Number.isInteger(part(value, "id"));
const isDraft = (value: unknown): value is CommentDraft =>
  isWritten(value) && (part(value, "editing") === null || Number.isInteger(part(value, "editing")));

const isNone = ({ comments, draft }: AgentComments) => comments.length === 0 && draft === null;

/** Stored comments, without what can't be read of them. */
export function parseComments(stored: string | null): ReadonlyMap<string, AgentComments> {
  let value: unknown = null;
  try {
    value = JSON.parse(stored ?? "null");
  } catch {
    // None of it.
  }
  const read = Object.entries(Object(value)).map(([agentId, kept]): [string, AgentComments] => {
    const comments = part(kept, "comments");
    const draft = part(kept, "draft");
    return [
      agentId,
      {
        comments: Array.isArray(comments) ? comments.filter(isComment) : [],
        draft: isDraft(draft) ? draft : null,
      },
    ];
  });
  return new Map(read.filter(([, kept]) => !isNone(kept)));
}

/** What is left once the comment being written is gathered. */
function gathered({ comments, draft }: AgentComments): AgentComments {
  if (draft === null || draft.text.trim() === "") return { comments, draft: null };
  const { at, text, editing } = draft;
  if (comments.some(({ id }) => id === editing)) {
    const changed = comments.map((one) => (one.id === editing ? { id: one.id, at, text } : one));
    return { comments: changed, draft: null };
  }
  const id = Math.max(0, ...comments.map((one) => one.id)) + 1;
  return { comments: [...comments, { id, at, text }], draft: null };
}

/** `one` on the lines that `to` gives for its own: itself, where those are the same. */
function movedBy<T extends { readonly at: Quoted }>(one: T, to: (at: Quoted) => Quoted): T {
  const at = to(one.at);
  return at === one.at ? one : { ...one, at };
}

/** One for the whole page, so that comments outlive the panel they were written in. */
export function createComments(
  storage: CommentStorage,
  events: StorageEvents,
  client: Pick<Client, "onUnpaired">,
): CommentsStore {
  let state = parseComments(storage.read(COMMENTS_KEY));
  const wakes = new Set<() => void>();
  /** The agents whose comments only this page has, as they couldn't be stored. */
  const unkept = new Set<string>();
  const show = (next: ReadonlyMap<string, AgentComments>) => {
    state = next;
    for (const wake of wakes) wake();
  };
  const of = (agentId: string) => state.get(agentId) ?? NO_COMMENTS;
  const change = (agentId: string, make: (was: AgentComments) => AgentComments) => {
    const next = new Map(state);
    const was = of(agentId);
    const now = make(was);
    if (now === was) return;
    if (isNone(now)) next.delete(agentId);
    else next.set(agentId, now);
    const stored = next.size === 0 ? null : JSON.stringify(Object.fromEntries(next));
    storage.write(COMMENTS_KEY, stored);
    // A write that fails is dropped without a word.
    if (storage.read(COMMENTS_KEY) === stored) unkept.clear();
    else unkept.add(agentId);
    show(next);
  };
  const redraft = (agentId: string, over: Partial<CommentDraft>) =>
    change(agentId, ({ comments, draft }) => ({
      comments,
      draft: draft === null ? null : { ...draft, ...over },
    }));
  events.addEventListener("storage", ({ key }) => {
    // A null key is another tab clearing all of storage.
    if (key !== null && key !== COMMENTS_KEY) return;
    const next = new Map(parseComments(storage.read(COMMENTS_KEY)));
    for (const agentId of unkept) next.set(agentId, of(agentId));
    show(next);
  });
  client.onUnpaired((why) => {
    // Only a browser that was cut off gives them up: one that lost its key pairs again and goes on.
    if (why !== "removed") return;
    storage.write(COMMENTS_KEY, null);
    unkept.clear();
    show(new Map());
  });
  return {
    of,
    open: (agentId, at) =>
      change(agentId, (was) => ({ ...gathered(was), draft: { at, text: "", editing: null } })),
    move: (agentId, at) => redraft(agentId, { at }),
    edit: (agentId, id) =>
      change(agentId, (was) => {
        const { comments } = gathered(was);
        const one = comments.find((comment) => comment.id === id);
        return {
          comments,
          draft: one === undefined ? null : { at: one.at, text: one.text, editing: id },
        };
      }),
    write: (agentId, text) => redraft(agentId, { text }),
    add: (agentId) => change(agentId, gathered),
    cancel: (agentId) => change(agentId, ({ comments }) => ({ comments, draft: null })),
    remove: (agentId, id) =>
      change(agentId, ({ comments, draft }) => ({
        comments: comments.filter((comment) => comment.id !== id),
        draft,
      })),
    take: (agentId, sent) =>
      change(agentId, ({ comments, draft }) => ({
        comments: comments.filter(
          ({ id, text }) => !sent.some((one) => one.id === id && one.text === text),
        ),
        draft,
      })),
    agents: () => [...state.keys()],
    forget: (agentId) => change(agentId, () => NO_COMMENTS),
    follow: (agentId, to) =>
      change(agentId, (was) => {
        const comments = was.comments.map((one) => movedBy(one, to));
        const draft = was.draft === null ? null : movedBy(was.draft, to);
        const isMoved =
          draft !== was.draft || comments.some((one, nth) => one !== was.comments[nth]);
        return isMoved ? { comments, draft } : was;
      }),
    isKept: (agentId) => !unkept.has(agentId) || isNone(of(agentId)),
    watch(wake) {
      wakes.add(wake);
      return () => {
        wakes.delete(wake);
      };
    },
  };
}

/** Takes any answer: that there is one is all that is asked. */
const ANY = { parse: (value: unknown) => value };

/**
 * Forgets the comments on agents the daemon no longer has, each time the page reaches it, until the
 * returned stop. Any other failure says nothing of the agent.
 */
export function forgetGone(
  comments: Pick<CommentsStore, "agents" | "forget">,
  client: Pick<Client, "get" | "onUp">,
): () => void {
  const ask = async (agentId: string) => {
    try {
      await client.get(`/v1/views/agent?id=${encodeURIComponent(agentId)}`, ANY);
    } catch (error) {
      if (error instanceof ProblemError && error.problem.code === "not_found") {
        comments.forget(agentId);
      }
    }
  };
  return client.onUp(() => {
    for (const agentId of comments.agents()) void ask(agentId);
  });
}
