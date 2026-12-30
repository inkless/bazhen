import {
  accessSync,
  constants,
  lstatSync,
  readlinkSync,
  realpathSync,
  statSync,
  type Stats,
} from "node:fs";
import { dirname, join, resolve, sep } from "node:path";

/**
 * Bazhen's programs, as the app carries them and finds them on this computer: a folder for each
 * version under one root, and a link there that says which of them counts. `bazhen install` puts them
 * there (`crates/bazhen-install`); this only looks.
 */

const RUN = ["bazhen", "bazhen-daemon", "bazhen-holder", "bazhen-hook"] as const;
/** All an install is. */
export const FILES = [...RUN, "install.json", "licences.txt"] as const;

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
  root: join(home, ".local", "share", "bazhen-versions"),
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
    const folder = realpathSync(join(root, "current"));
    return isWhole(folder) ? folder : null;
  } catch {
    return null;
  }
}

/** Whether something else than a link into this install has the name of the command. */
export function isTaken({ root, command }: Places): boolean {
  let at: Stats;
  try {
    at = lstatSync(command);
  } catch {
    // Where it can't be looked for, making it fails, and says why.
    return false;
  }
  if (!at.isSymbolicLink()) return true;
  return !resolve(dirname(command), readlinkSync(command)).startsWith(root + sep);
}
