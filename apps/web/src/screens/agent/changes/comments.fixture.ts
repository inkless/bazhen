import { type ReactNode, createElement } from "react";
import { ToastsProvider } from "../../../shell/toasts.tsx";
import { StreamsContext } from "../../../terminal/streams.ts";
import { fakeStreams } from "../../../terminal/terminal.fixture.ts";
import type { Quoted } from "../../../subjects/comments.ts";
import { fakeSubjects } from "../../../subjects/subjects.fixture.ts";
import { diffLines, quoted } from "./diff-lines.ts";
import type { RepositoryChanges } from "../../../subjects/changes.ts";
import type { SentTo } from "./sending.ts";

/** The agent whose comments these are. */
export const AGENT = "a";

/** Codex at work, which takes comments as mail and has no terminal on the page. */
export const SENT_TO: SentTo = {
  agentId: AGENT,
  agent: { label: "@LK-214", harness: "codex", state: "running", activity: "working" },
  terminalId: null,
  onTerminal: () => undefined,
};

export type Streams = ReturnType<typeof fakeStreams>;

/** `node` in an app of `subjects`, its terminals over `streams`. */
export const inApp = (
  { Provide }: ReturnType<typeof fakeSubjects>,
  node: ReactNode,
  streams: Streams = fakeStreams({ screen: "" }),
) =>
  createElement(
    Provide,
    null,
    createElement(StreamsContext, { value: streams }, createElement(ToastsProvider, null, node)),
  );

/** The lines `from` to `to`, from 0, of what git says of the file at `path` in `repository`. */
export function linesAt(
  repository: RepositoryChanges,
  path: string,
  from: number,
  to = from,
): Quoted {
  const text = repository.files.find((file) => file.path === path)?.text ?? "";
  const at = quoted({ repository: repository.folder, path }, diffLines(text), { from, to });
  if (at === null) throw new Error(`${path} has no lines ${String(from)} to ${String(to)}`);
  return at;
}

/** Subjects where the agent has `comments`, each on its lines, and `draft` half written. */
export function commented(
  comments: readonly (readonly [Quoted, string])[],
  draft?: readonly [Quoted, string],
  answer?: () => unknown,
) {
  const subjects = fakeSubjects(answer);
  const store = subjects.stores.comments;
  for (const [at, text] of comments) {
    store.open(AGENT, at);
    store.write(AGENT, text);
    store.add(AGENT);
  }
  if (draft !== undefined) {
    store.open(AGENT, draft[0]);
    store.write(AGENT, draft[1]);
  }
  return subjects;
}

/** `subjects` on a device that has no room for comments. */
export function unstored(subjects: ReturnType<typeof fakeSubjects>) {
  Object.assign(subjects.stores.comments, { isKept: () => false });
  return subjects;
}
