import type { CreateTaskRequest } from "@bazhen/protocol/web";

/** The longest title a task takes, in characters. */
const TITLE_MAX = 200;

/**
 * The task `words` ask for: the first line is its title and the rest its brief. With no more than
 * a line, or a first line too long for a title, the brief is all of it.
 */
export function taskOf(words: string): Pick<CreateTaskRequest, "title" | "brief"> {
  const all = words.trim();
  const [first = "", ...rest] = all.split("\n");
  const line = Array.from(first.trim().replace(/\s+/g, " "));
  if (line.length > TITLE_MAX) {
    return { title: `${line.slice(0, TITLE_MAX - 1).join("")}…`, brief: all };
  }
  return { title: line.join(""), brief: rest.join("\n").trim() || all };
}
