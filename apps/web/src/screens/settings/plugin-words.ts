import type { PluginContents, PluginFile, PluginRow } from "../../subjects/plugins.ts";
import { when } from "./program-words.ts";
import { seconds } from "./ReadText.tsx";

const CHANGED: Readonly<Record<PluginRow["changed"][number], string>> = {
  files: "files",
  folder: "folder",
  leads_to: "place its folder leads to",
  pages: "pages",
};
const LISTED = new Intl.ListFormat("en-GB");

/** The daemon's reason `text` as a sentence of its own or the end of one. */
export const ended = (text: string) => (/[.!?…]$/u.test(text) ? text : `${text}.`);

const capital = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);

/** Where a plugin stands, and what the person can do about it. */
export interface PluginStanding {
  readonly said: string;
  /** What the button that shows its files says; null when there is nothing to show. */
  readonly read: string | null;
}

export function pluginStanding(plugin: PluginRow): PluginStanding {
  const { state, changed, problem, confirmation, wontRun } = plugin;
  const why = problem ?? "it can't be read";
  /** What is so of what was confirmed, whatever its folder holds. */
  const still =
    confirmation === null
      ? ""
      : wontRun === null
        ? " What you confirmed still runs."
        : // Its folder may be mended by now, and what was confirmed isn't.
          ` ${changed.length > 0 ? "What you confirmed" : "It"} doesn't run, as ${ended(wontRun)}`;
  const words: Record<PluginRow["state"], PluginStanding> = {
    waiting: {
      said: "Waiting for you. It doesn't run until you confirm it.",
      read: "Read and confirm",
    },
    confirmed:
      wontRun === null
        ? {
            said:
              confirmation === null
                ? "Confirmed."
                : `Confirmed on ${confirmation.deviceName}, ${when(confirmation.at)}.`,
            read: "Read",
          }
        : { said: still.trim(), read: "Read and confirm" },
    changed: {
      said: `${
        changed.length === 0 ? "It" : `Its ${LISTED.format(changed.map((what) => CHANGED[what]))}`
      } changed since you confirmed it.${still}`,
      read: changed.length === 0 ? "Read and confirm" : "Read the change",
    },
    missing: { said: `Its folder is gone: ${ended(why)}${still}`, read: null },
    unusable: {
      // Often one reason for both, as an `api` that is no longer taken.
      said:
        wontRun !== null && why.endsWith(wontRun)
          ? `Doesn't run, and can't be confirmed. ${capital(ended(wontRun))}`
          : `Can't be confirmed: ${ended(why)}${still}`,
      read: null,
    },
    stopped: {
      said: `Stopped. It doesn't run until you confirm it again.${
        problem === null ? "" : ` It can't be confirmed as it is: ${ended(problem)}`
      }`,
      read: problem === null ? "Read and confirm" : null,
    },
  };
  return words[state];
}

/** What each part a plugin may have is for; one this page doesn't know goes by its own name. */
const PARTS: Readonly<Record<string, string>> = {
  links: "Labels links",
  alerts: "Sends alerts",
  page: "Makes a page",
};

/** What a part does, with the script it runs and for how long at most. */
export function partSaid({ name, run, timeLimitSeconds }: PluginContents["parts"][number]): string {
  const does = Object.hasOwn(PARTS, name) ? PARTS[name] : `[${name}]`;
  return `${does}: runs ${run}, for up to ${seconds(timeLimitSeconds)}.`;
}

/** What a person reads of one file: all of it, its changed lines, or only that something of it is new. */
export type ReadFile =
  | { readonly kind: "whole" | "new" | "marked"; readonly now: PluginFile }
  | { readonly kind: "changed"; readonly now: PluginFile; readonly was: PluginFile }
  | { readonly kind: "removed"; readonly was: PluginFile };

/** What is to be read of the files, by path: all where nothing was confirmed, else what differs. */
export function filesToRead(now: PluginContents, confirmed: PluginContents | null): ReadFile[] {
  if (confirmed === null) return now.files.map((file) => ({ kind: "whole", now: file }));
  const had = new Map(confirmed.files.map((file) => [file.path, file]));
  const has = new Set(now.files.map(({ path }) => path));
  const read = now.files.flatMap((file): ReadFile[] => {
    const was = had.get(file.path);
    if (was === undefined) return [{ kind: "new", now: file }];
    if (was.text !== file.text) return [{ kind: "changed", now: file, was }];
    return was.isProgram === file.isProgram ? [] : [{ kind: "marked", now: file }];
  });
  const removed = confirmed.files.filter(({ path }) => !has.has(path));
  return [...read, ...removed.map((was): ReadFile => ({ kind: "removed", was }))];
}

const counted = (count: number, one: string, many: string) =>
  `${count} ${count === 1 ? one : many}`;

/** How many lines `text` has, a last one that doesn't end counted too. */
const lines = (text: string) =>
  text.split("\n").length - (text.endsWith("\n") || text === "" ? 1 : 0);

/** What stands beside a file's name: whether it is a program, what is new of it, how long it is. */
export function fileNote(file: ReadFile): string {
  if (file.kind === "removed") return "removed";
  const { isProgram, text } = file.now;
  const other = file.kind === "marked" ? !isProgram : isProgram;
  const wasProgram = file.kind === "changed" ? file.was.isProgram : other;
  const plain = isProgram ? ["a program"] : [];
  const mark =
    isProgram === wasProgram ? plain : [isProgram ? "now a program" : "no longer a program"];
  const isNew = file.kind === "new" ? ["new"] : [];
  const unchanged = file.kind === "marked" ? ["its text is unchanged"] : [];
  return [...isNew, ...mark, ...unchanged, counted(lines(text), "line", "lines")].join(", ");
}

/** What of a plugin's files is shown, and that the rest is as it was confirmed. */
export function filesSaid(
  read: readonly ReadFile[],
  now: PluginContents,
  isWhole: boolean,
): string {
  const all = now.files.length;
  if (isWhole) return `${counted(all, "file", "files")}, all below.`;
  if (read.length === 0) return "Its files are as you confirmed them, so none is shown.";
  const removed = read.filter(({ kind }) => kind === "removed").length;
  const added = read.filter(({ kind }) => kind === "new").length;
  const changed = read.length - removed - added;
  const parts = [
    ...(changed > 0 ? [`${counted(changed, "file", "files")} changed`] : []),
    ...(added > 0 ? [counted(added, "new file", "new files")] : []),
    ...(removed > 0 ? [counted(removed, "file removed", "files removed")] : []),
  ];
  const same = all - changed - added;
  const rest =
    same === 0
      ? ""
      : ` ${counted(same, "other file is as you confirmed it, so it isn't", "other files are as you confirmed them, so they aren't")} shown.`;
  return `${LISTED.format(parts)}.${rest}`;
}

/** What in the folder isn't part of the plugin; null where all is. */
export function leftOut(names: readonly string[], more: number): string | null {
  if (names.length === 0) return null;
  const all = [...names, ...(more > 0 ? [`${more} more`] : [])];
  return `Left out, and no part of the plugin: ${LISTED.format(all)}.`;
}
