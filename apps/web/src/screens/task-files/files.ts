import type { FolderFile } from "../../subjects/task-files.ts";

/** How a file is shown: Markdown drawn, HTML in a frame closed off, any other as its text. */
export type Shown = "markdown" | "html" | "text";

/** What kind of file `path` is, by its name's end: a few letters for it, and how it is shown. */
export function kindOf(path: string): { readonly tag: string; readonly shown: Shown } {
  const name = path.slice(path.lastIndexOf("/") + 1);
  const dot = name.lastIndexOf(".");
  const end = dot > 0 ? name.slice(dot + 1).toUpperCase() : "";
  if (end === "MD" || end === "MARKDOWN") return { tag: "MD", shown: "markdown" };
  if (end === "HTML" || end === "HTM") return { tag: "HTML", shown: "html" };
  return { tag: /^[A-Z\d]{1,4}$/.test(end) ? end : "FILE", shown: "text" };
}

/** A file's size in words: `640 B`, `2.1 KB`, `48 KB`, `1.4 MB`. */
export function sizeOf(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let size = bytes / 1024;
  let unit = 0;
  // What would round to 1024 is one of the next unit.
  while (size >= 1023.5 && unit < units.length - 1) {
    size /= 1024;
    unit += 1;
  }
  return `${size < 9.95 ? size.toFixed(1) : Math.round(size)} ${units[unit]}`;
}

/** The files every task's agents are told to write, in the order they are offered. */
const MAIN: readonly string[] = ["plan.md", "notes.md", "handoff.md"];

export const mainFiles = (files: readonly FolderFile[]) =>
  files.filter(({ path }) => MAIN.includes(path));

/** `part` of an address with its escapes read, or as it is when they can't be. */
export function unescaped(part: string): string {
  try {
    return decodeURIComponent(part);
  } catch {
    return part;
  }
}

/** The path in the task's folder that `href`, written in the file at `from`, leads to, if to one. */
export function pathFrom(from: string, href: string): string | undefined {
  const [address = ""] = href.split(/[?#]/);
  if (address === "" || address.startsWith("/") || /^[a-z][a-z\d+.-]*:/i.test(address)) {
    return undefined;
  }
  const at = from.split("/").slice(0, -1);
  for (const part of address.split("/").map(unescaped)) {
    if (part === "..") {
      if (at.pop() === undefined) return undefined;
    } else if (part !== "." && part !== "") at.push(part);
  }
  return at.join("/");
}

/** `href` as a link that may be opened outside the app: http or https alone. */
export function outsideLink(href: string): string | undefined {
  if (!URL.canParse(href)) return undefined;
  const url = new URL(href);
  return url.protocol === "http:" || url.protocol === "https:" ? url.href : undefined;
}
