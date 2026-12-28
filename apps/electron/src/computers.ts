import { existsSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { movedTo } from "./dragging.ts";
import type { Computer } from "./remote/line.ts";
import { isDestination } from "./remote/ssh.ts";
import { type Greeting, shownLine } from "./remote/lines.ts";

/** The longest name a computer goes by here. */
export const NAME_MAX = 64;

/** A computer the person added, as the app keeps it. Never a pass, an address or a title. */
export interface Kept extends Computer {
  /**
   * The port its page is opened at here: the page's own settings go by it, so it stays. Null before
   * the first time.
   */
  readonly door: number | null;
  /** Whether the person named it here. Its own name, which it says at each greeting, then isn't taken. */
  readonly isRenamed: boolean;
}

/** `computer` as it is known once it greeted: where its page is, and its name if it has one to take. */
export function greetedAs(computer: Kept, { port, name }: Pick<Greeting, "port" | "name">): Kept {
  const own = computer.isRenamed ? "" : shownLine(name ?? "", NAME_MAX);
  return { ...computer, port, name: own || computer.name };
}

/** `computer` as the person named it, or with nothing typed left to go by its own name again. */
export function namedAs(computer: Kept, typed: string): Kept {
  const name = shownLine(typed, NAME_MAX);
  if (name === "") return { ...computer, isRenamed: false };
  return name === computer.name ? computer : { ...computer, name, isRenamed: true };
}

const isPort = (value: unknown): value is number =>
  typeof value === "number" && Number.isInteger(value) && value > 0 && value < 65_536;

/** The computer `value` tells of; null for one that isn't as the app wrote it. */
function keptIn(value: unknown): Kept | null {
  if (typeof value !== "object" || value === null) return null;
  const {
    destination,
    daemonId,
    port,
    appId,
    name,
    door,
    isRenamed,
  }: Partial<Record<string, unknown>> = {
    ...value,
  };
  if (typeof destination !== "string" || !isDestination(destination)) return null;
  if (typeof daemonId !== "string" || !/^host_[0-9a-f]{32}$/.test(daemonId)) return null;
  if (typeof appId !== "string" || !/^[0-9a-f]{32}$/.test(appId)) return null;
  if (typeof name !== "string" || shownLine(name, NAME_MAX) === "") return null;
  if (!isPort(port) || !isPort(door)) return null;
  return {
    destination,
    daemonId,
    port,
    appId,
    name: shownLine(name, NAME_MAX),
    door,
    // An app from before this was kept never said.
    isRenamed: isRenamed === true,
  };
}

/** What `file` keeps, and whether all of it could be read. */
function read(file: string): { readonly all: readonly Kept[]; readonly isWhole: boolean } {
  let said: unknown;
  try {
    said = JSON.parse(readFileSync(file, "utf8"));
  } catch (error) {
    // Where there is no file none was added yet.
    const isMissing = error instanceof Error && "code" in error && error.code === "ENOENT";
    return { all: [], isWhole: isMissing };
  }
  if (!Array.isArray(said)) return { all: [], isWhole: false };
  const all = new Map<string, Kept>();
  for (const one of said) {
    const kept = keptIn(one);
    if (kept !== null && !all.has(kept.daemonId)) all.set(kept.daemonId, kept);
  }
  return { all: [...all.values()], isWhole: all.size === said.length };
}

/** Puts `file` aside under a name that none has yet, for the person to look at. */
function setAside(file: string): void {
  let to = `${file}.unread`;
  for (let more = 2; existsSync(to); more += 1) to = `${file}.unread-${more}`;
  renameSync(file, to);
  console.error(`bazhen: not all of the computers you added could be read: see ${to}`);
}

/** The other computers, as `file` keeps them from one start to the next, in the strip's order. */
export function computersIn(file: string) {
  let { all, isWhole } = read(file);
  const write = (next: readonly Kept[]) => {
    // First, as it holds for this run whatever becomes of the file.
    all = next;
    try {
      // What couldn't be read isn't written over.
      if (!isWhole) setAside(file);
      isWhole = true;
      // Whole or not at all, and for this person's eyes: it names where they log in.
      writeFileSync(`${file}.new`, `${JSON.stringify(next, null, 2)}\n`, { mode: 0o600 });
      renameSync(`${file}.new`, file);
    } catch (error) {
      console.error(`bazhen: the computers you added aren't kept: ${String(error)}`);
    }
  };
  return {
    all: () => all,
    /** Keeps `computer`, in the place of what was known of it, or as the last. */
    keep(computer: Kept) {
      const isKnown = all.some(({ daemonId }) => daemonId === computer.daemonId);
      write(
        isKnown
          ? all.map((one) => (one.daemonId === computer.daemonId ? computer : one))
          : [...all, computer],
      );
    },
    /** Puts one at the place `to` among them, the first being 0. */
    move(daemonId: string, to: number) {
      write(
        movedTo(
          all,
          all.findIndex((one) => one.daemonId === daemonId),
          to,
        ),
      );
    },
    forget(daemonId: string) {
      write(all.filter((one) => one.daemonId !== daemonId));
    },
  };
}
export type Computers = ReturnType<typeof computersIn>;
