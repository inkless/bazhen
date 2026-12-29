import {
  accessSync,
  constants,
  lstatSync,
  readlinkSync,
  realpathSync,
  statSync,
  type Stats,
} from "node:fs";
import { mkdir, open, readFile, readdir, rename, rm, symlink } from "node:fs/promises";
import { dirname, join, resolve, sep } from "node:path";

/**
 * Bazhen's programs, as the app carries them and puts them on this computer: a folder for each
 * version under one root, and a link there that says which of them counts. Each step is one of its
 * own, and one cut short leaves what the next try mends.
 */

const RUN = ["bazhen", "bazhen-daemon", "bazhen-holder", "bazhen-hook"] as const;
/** All an install is. */
export const FILES = [...RUN, "install.json", "licences.txt"] as const;

/** The link beside the versions that leads to the one in use. */
const CURRENT = "current";
/** What a step makes before it counts, and what it takes the place of until it is gone. */
const FRESH = ".new";
const OLD = ".old";

/** Where a person's install is, and the command their terminals may find. */
export interface Places {
  readonly root: string;
  readonly command: string;
}

/**
 * The places in the home folder `home`. Always these: the app may not know where the person's login
 * files put their data.
 */
export const placesIn = (home: string): Places => ({
  root: join(home, ".local", "share", "bazhen-app"),
  command: join(home, ".local", "bin", "bazhen"),
});

/** The folder of the programs an app brings along, `resources` being its own folder of those. */
export const carriedIn = (resources: string): string => join(resources, "bazhen");

const isRun = (name: string) => RUN.some((program) => program === name);

/** Whether `folder` holds all of an install, each program one that can be run. */
export function isWhole(folder: string): boolean {
  try {
    return FILES.every((name) => {
      const file = join(folder, name);
      if (isRun(name)) accessSync(file, constants.X_OK);
      return statSync(file).isFile();
    });
  } catch {
    return false;
  }
}

/**
 * The folder of the version in use under `root`; null where there is none, or not all of it. It is
 * the version's own, never a path through the link: Bazhen finds its other programs beside the one
 * that was started, and the link may lead elsewhere by then.
 */
export function installedIn({ root }: Places): string | null {
  try {
    const folder = realpathSync(join(root, CURRENT));
    return isWhole(folder) ? folder : null;
  } catch {
    return null;
  }
}

/** What a folder's name may be made of: a version, as a program says its own. */
const VERSION = /^\d+\.\d+\.\d+[\w.+-]*$/;

/** Whether a step of an install's makes `name`, and takes it away by its end. */
function isPassing(name: string): boolean {
  const end = [FRESH, OLD].find((one) => name.endsWith(one));
  if (end === undefined) return false;
  const of = name.slice(0, -end.length);
  return of === CURRENT || VERSION.test(of);
}

/** Takes away what a step that was cut short left under `root`. Whatever else is there stays. */
export async function tidy({ root }: Places): Promise<void> {
  const names = await readdir(root).catch(() => []);
  const left = names.filter(isPassing);
  await Promise.all(left.map((name) => rm(join(root, name), { recursive: true, force: true })));
}

/** Has what was written to `path`, a file or a folder's list of names, outlive a loss of power. */
async function settle(path: string): Promise<void> {
  const held = await open(path, "r");
  try {
    await held.sync();
  } finally {
    await held.close();
  }
}

/** Whether `folder` is an install of the very files in `carried`. */
async function isSame(carried: string, folder: string): Promise<boolean> {
  if (!isWhole(folder)) return false;
  for (const name of FILES) {
    const [ours, theirs] = await Promise.all([
      readFile(join(carried, name)),
      readFile(join(folder, name)),
    ]);
    if (!ours.equals(theirs)) return false;
  }
  return true;
}

/** Copies one file, and returns once it would outlive a loss of power. */
async function copiedFile(from: string, to: string, runs: boolean): Promise<void> {
  const file = await open(to, "wx", runs ? 0o755 : 0o644);
  try {
    await file.writeFile(await readFile(from));
    await file.sync();
  } finally {
    await file.close();
  }
}

/** Copies what `carried` holds of an install to `fresh`, a folder that isn't there. */
async function copied(carried: string, fresh: string): Promise<void> {
  await mkdir(fresh);
  // Each to its end, so that none is still written once another has failed.
  const ends = await Promise.allSettled(
    FILES.map((name) => copiedFile(join(carried, name), join(fresh, name), isRun(name))),
  );
  for (const end of ends) if (end.status === "rejected") throw end.reason;
  await settle(fresh);
  if (!(await isSame(carried, fresh))) throw new Error(`${fresh} isn't what was copied to it`);
}

/**
 * Puts the folder `fresh` in the place of `folder`, which is there or isn't. The old one is away
 * under another name meanwhile, and back where the new one can't take its place.
 */
export async function replace(folder: string, fresh: string): Promise<void> {
  const old = `${folder}${OLD}`;
  await rename(folder, old).catch((error: unknown) => {
    if (codeOf(error) !== "ENOENT") throw error;
  });
  try {
    await rename(fresh, folder);
  } catch (error) {
    // There may have been none.
    await rename(old, folder).catch(() => undefined);
    throw error;
  }
}

/**
 * Puts the programs in `carried` under `places` as `version`, and gives their folder. The same files
 * there already are left as they are. Others under that version give way: a Bazhen that runs from them
 * goes on without them.
 */
export async function put(carried: string, places: Places, version: string): Promise<string> {
  if (!VERSION.test(version)) throw new Error(`${JSON.stringify(version)} isn't a version`);
  const folder = join(places.root, version);
  await tidy(places);
  if (await isSame(carried, folder)) return folder;
  const fresh = `${folder}${FRESH}`;
  try {
    await mkdir(places.root, { recursive: true });
    await copied(carried, fresh);
    await replace(folder, fresh);
    await settle(places.root);
  } catch (error) {
    // It may be a full disk, which this gives back.
    await rm(fresh, { recursive: true, force: true }).catch(() => undefined);
    throw error;
  }
  await tidy(places);
  return folder;
}

/** Puts a link to `to` at `path`, in one step, in place of the one there, by way of one at `fresh`. */
async function relink(to: string, path: string, fresh: string): Promise<void> {
  await symlink(to, fresh);
  await rename(fresh, path);
}

/** Has `version`, which is there, be the one in use. */
export async function turnTo({ root }: Places, version: string): Promise<void> {
  const fresh = join(root, `${CURRENT}${FRESH}`);
  await rm(fresh, { force: true });
  await relink(version, join(root, CURRENT), fresh);
  await settle(root);
}

/** What has a name: nothing, a link into this install, or something else. */
export type Name = "free" | "ours" | "taken";

/** What has the name of the command. */
export const nameOf = ({ root, command }: Places): Name => whoseIs(command, root);

function whoseIs(path: string, root: string): Name {
  let at: Stats;
  try {
    at = lstatSync(path);
  } catch {
    // Where it can't be looked for, making it fails, and says why.
    return "free";
  }
  if (!at.isSymbolicLink()) return "taken";
  const to = resolve(dirname(path), readlinkSync(path));
  return to.startsWith(root + sep) ? "ours" : "taken";
}

/** Puts the command where terminals may find it. Whatever else has its name stays. */
export async function link(places: Places): Promise<void> {
  const name = nameOf(places);
  if (name === "taken") return;
  const to = join(places.root, CURRENT, "bazhen");
  if (name === "ours") {
    // Among the person's own programs, so by a name that none of theirs has.
    const fresh = join(dirname(places.command), `.bazhen-app${FRESH}`);
    if (whoseIs(fresh, places.root) === "ours") await rm(fresh);
    await relink(to, places.command, fresh);
    return;
  }
  await mkdir(dirname(places.command), { recursive: true }).catch((error: unknown) => {
    // A file is there: the link then fails for that, in words that `whyNot` has.
    if (codeOf(error) !== "EEXIST") throw error;
  });
  await symlink(to, places.command);
}

const codeOf = (error: unknown): unknown =>
  error instanceof Error && "code" in error ? error.code : undefined;

const WHY: Readonly<Record<string, string>> = {
  ENOSPC: "the disk is full",
  EDQUOT: "your share of the disk is used up",
  EACCES: "you may not write there",
  EPERM: "you may not write there",
  EROFS: "that disk can only be read",
  ENOTDIR: "a file is where a folder has to be",
};

/** The place that `error` is about. Of a link that couldn't be made, `path` is where it leads. */
function placeOf(error: unknown): string | undefined {
  if (!(error instanceof Error)) return undefined;
  if ("dest" in error && typeof error.dest === "string") return error.dest;
  return "path" in error && typeof error.path === "string" ? error.path : undefined;
}

/** Why a step failed, for the person: which place it was, and what was wrong with it. */
export function whyNot(error: unknown, { root }: Places): string {
  const why = WHY[String(codeOf(error))];
  if (why === undefined) return error instanceof Error ? error.message : String(error);
  return `${placeOf(error) ?? root} can't be written: ${why}.`;
}
