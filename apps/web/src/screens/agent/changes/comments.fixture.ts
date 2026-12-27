import type { Quoted } from "../../../subjects/comments.ts";
import { fakeSubjects } from "../../../subjects/subjects.fixture.ts";
import { diffLines, quoted } from "./diff-lines.ts";
import type { RepositoryChanges } from "../../../subjects/changes.ts";

/** The agent whose comments these are. */
export const AGENT = "a";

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
) {
  const subjects = fakeSubjects();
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
