import { fileURLToPath } from "node:url";
import { readBuilt, sourceTimes, staleBuild } from "../../scripts/gallery-build.ts";

const ROOT = fileURLToPath(new URL("../..", import.meta.url));

/** Before any test: the build being served is of the sources as they are, and how long it took. */
export default function setup(): void {
  const { began, took } = readBuilt(`${ROOT}/apps/web/dist-gallery`);
  const why = staleBuild(began, sourceTimes(ROOT));
  if (why !== undefined) throw new Error(why);
  console.log(`gallery: built in ${(took / 1000).toFixed(1)} s, from the sources as they are`);
}
