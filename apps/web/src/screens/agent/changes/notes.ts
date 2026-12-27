import type { AgentComments, Comment, CommentDraft } from "../../../subjects/comments.ts";
import { type DiffLine, found, type Span } from "./diff-lines.ts";
import { fileId } from "./files.ts";

/** What stands among a file's lines: a gathered comment, or the field one is written in. */
export type Note =
  | { readonly kind: "comment"; readonly comment: Comment; readonly span: Span | null }
  | { readonly kind: "writing"; readonly at: CommentDraft["at"]; readonly span: Span | null };

/** A note as the library carries it: its types take a union for one of its members. */
export interface Noted {
  readonly note: Note;
}

/**
 * The notes of each file, by its id, each with where its lines are now: null for one whose lines are
 * gone. The field is its file's first, as the library knows a file's notes by their order: a comment
 * that comes or goes would otherwise draw the field anew, and take the focus from it.
 */
export function notesOf(
  { comments, draft }: AgentComments,
  linesOf: (id: string) => readonly DiffLine[],
): ReadonlyMap<string, readonly Note[]> {
  const notes: Note[] = comments
    .filter(({ id }) => id !== draft?.editing)
    .map((comment) => ({
      kind: "comment",
      comment,
      span: found(linesOf(fileId(comment.at)), comment.at),
    }));
  if (draft !== null) {
    const { at } = draft;
    notes.unshift({ kind: "writing", at, span: found(linesOf(fileId(at)), at) });
  }
  const byFile = new Map<string, Note[]>();
  for (const note of notes) {
    const id = fileId(note.kind === "writing" ? note.at : note.comment.at);
    byFile.set(id, [...(byFile.get(id) ?? []), note]);
  }
  return byFile;
}

/** Where the library draws `note`: under the last of its lines, or over the file's first. */
export function placedUnder(
  { span }: Note,
  lines: readonly DiffLine[],
): { readonly side: DiffLine["side"]; readonly lineNumber: number } {
  const last = span === null ? undefined : lines[span.to];
  return last === undefined
    ? { side: "additions", lineNumber: 0 }
    : { side: last.side, lineNumber: last.line };
}
