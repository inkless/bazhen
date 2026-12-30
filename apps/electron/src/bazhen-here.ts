import { readlinkSync, realpathSync } from "node:fs";
import { dirname, join, resolve, sep } from "node:path";
import type { Bazhen } from "./opening.ts";
import {
  carriedIn,
  installedIn,
  isDamaged,
  isTaken,
  isWhole,
  placesIn,
  versionIn,
} from "./programs.ts";
import { isOlder } from "./releases.ts";
import type { Command } from "./setup-page.ts";
import { found, putHere, started } from "./starting.ts";

const programIn = (folder: string) => join(folder, "bazhen");

/** Whether `path` leads into `folder`. */
function isWithin(path: string, folder: string): boolean {
  try {
    return realpathSync(path).startsWith(realpathSync(folder) + sep);
  } catch {
    return false;
  }
}

/** Where the link at `path` leads; null where it is none. */
function leadsTo(path: string): string | null {
  try {
    return resolve(dirname(path), readlinkSync(path));
  } catch {
    return null;
  }
}

/**
 * Bazhen on this computer: the app's own install in the home folder `home`, and the programs the app
 * brings along in `resources`, its own folder of what isn't its code, which are of its own `version`. An
 * app without those can start what it installed before, and set up nothing.
 */
export function bazhenHere(home: string, resources: string, version: string): Bazhen {
  const places = placesIn(home);
  const carried = carriedIn(resources);
  return {
    installed() {
      const folder = installedIn(places);
      return folder === null ? null : programIn(folder);
    },
    carries: () => isWhole(carried),
    async damaged() {
      const inUse = versionIn(places);
      if (inUse === null || !(await isDamaged(join(places.root, inUse)))) return null;
      return { version: inUse, isNewer: isOlder(version, inUse) };
    },
    async find() {
      const said = await found(programIn(carried));
      // One in the app's own folder that `installed` didn't take is broken, and a set-up mends it.
      const isBroken = said.bazhen !== null && isWithin(said.bazhen, places.root);
      return isBroken ? { ...said, bazhen: null } : said;
    },
    command(path): Command {
      if (isTaken(places)) return { is: "taken", leads: leadsTo(places.command) };
      const folder = dirname(places.command);
      const looks = path?.split(":").map((entry) => resolve(entry.replace(/^~(?=\/|$)/, home)));
      return { is: "ours", isOnPath: looks?.includes(folder) ?? null };
    },
    setUp: async (isLinked) => programIn(await putHere(programIn(carried), isLinked)),
    start({ bazhen, path }, says) {
      return started(bazhen, says, path === null ? process.env : { ...process.env, PATH: path });
    },
  };
}
