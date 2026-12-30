// What is new in a release: release/notes/<version>.md, which people read in the release's pull request.
// The whole is the release's text on GitHub; its first list is what an installed Bazhen shows.

/** As an installed Bazhen takes them: `Latest::read` in crates/bazhen-protocol/src/latest.rs. */
const LINES = 5;
const LENGTH = 200;

/** Where the notes of `version` are, in the checkout. */
export const notesFile = (version: string): string => `release/notes/${version}.md`;

/** The lines of the first list in `notes`, for latest.json's `news`, which are shown as they are. */
export function newsOf(notes: string): string[] {
  const lines = notes.split("\n");
  const first = lines.findIndex((line) => line.startsWith("- "));
  if (first < 0) throw new Error("The notes have no list of what is new: lines that begin with -");
  const list = lines.slice(first);
  const end = list.findIndex((line) => !/^(?:- | {2}\S)/.test(line));
  const news = (end < 0 ? list : list.slice(0, end))
    .join("\n")
    .slice(2)
    .split("\n- ")
    .map((item) => item.replaceAll(/\n {2}/g, " "));
  const marked = news.find((item) => /[`*_]|\]\(|^\s*-|<\w/.test(item));
  if (marked !== undefined) {
    throw new Error(`Bazhen shows this line as it is, so it has to be plain text: ${marked}`);
  }
  if (news.length > LINES)
    throw new Error(`Bazhen shows ${LINES} lines, and these are ${news.length}`);
  const long = news.find((item) => Array.from(item).length > LENGTH);
  if (long !== undefined)
    throw new Error(`Bazhen shows ${LENGTH} characters of a line at most: ${long}`);
  return news;
}
