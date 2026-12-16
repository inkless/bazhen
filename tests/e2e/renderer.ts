import { existsSync } from "node:fs";

/** Left by the browser stage of tests/real/Dockerfile: the one renderer that draws the gallery. */
export const RENDERER = "/etc/bazhen-gallery-renderer";

/**
 * Throws unless `marker` exists: a screenshot is compared only in the renderer that drew its
 * baseline, whatever config or filter started the run.
 */
export function refuseOutsideRenderer(marker: string = RENDERER): void {
  if (!existsSync(marker)) {
    throw new Error(
      `${marker} is missing: the gallery's screenshots are compared only in the renderer that ` +
        "drew their baselines. Run make test-gallery, or make gallery-baselines, which run them " +
        "in it on any Docker host.",
    );
  }
}
