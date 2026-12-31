/**
 * What a paste types. An app on an iPhone may copy a link as an address alone, with no text beside
 * it. A picture's address isn't typed: an empty paste has an agent look for the picture itself.
 */
export function pastedText({ clipboardData }: ClipboardEvent): string {
  if (clipboardData === null) return "";
  const text = clipboardData.getData("text/plain");
  if (text !== "") return text;
  if (Array.from(clipboardData.files).some(({ type }) => type.startsWith("image/"))) return "";
  return linksOf(clipboardData.getData("text/uri-list")).join("\n");
}

/** The links of a `text/uri-list`, whose lines that start with # are comments (RFC 2483). */
const linksOf = (list: string): string[] =>
  list
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line !== "" && !line.startsWith("#"));
