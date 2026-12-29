import { join } from "node:path";
import type { Bazhen } from "./opening.ts";
import {
  carriedIn,
  installedIn,
  isWhole,
  link,
  nameOf,
  placesIn,
  put,
  tidy,
  turnTo,
  whyNot,
} from "./programs.ts";
import { started, versionOf } from "./starting.ts";

const programIn = (folder: string) => join(folder, "bazhen");

/**
 * Bazhen on this computer: the app's own install in the home folder `home`, and the programs the app
 * brings along in `resources`, its own folder of what isn't its code. An app without those can start
 * what it installed before, and set up nothing.
 */
export function bazhenHere(home: string, resources: string): Bazhen {
  const places = placesIn(home);
  const carried = carriedIn(resources);
  return {
    installed() {
      const folder = installedIn(places);
      return folder === null ? null : programIn(folder);
    },
    carries: () => isWhole(carried),
    name: () => nameOf(places),
    async setUp(isLinked) {
      const version = await versionOf(programIn(carried));
      const folder = await put(carried, places, version);
      await turnTo(places, version);
      if (isLinked) await link(places);
      return programIn(folder);
    },
    whyNot: (error) => whyNot(error, places),
    start(bazhen, says) {
      // What a set-up that was cut short left is of no more use beside one that is whole.
      tidy(places).catch((error: unknown) => {
        console.error(`bazhen: what an install left can't be removed: ${String(error)}`);
      });
      return started(bazhen, says);
    },
  };
}
