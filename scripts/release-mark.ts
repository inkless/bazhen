// How a release is marked on GitHub: as a pre-release, and as the latest, which is the one every
// installed Bazhen asks for (docs/upgrades.md).
import { isNewer, RELEASE_TAG } from "./holder-major.ts";

export interface Mark {
  readonly prerelease: boolean;
  readonly latest: boolean;
}

const isBeta = (tag: string) => tag.includes("-beta.");

/**
 * The mark of the release `tag` beside those that are out, by their tags. Until there is a full
 * release a beta is all there is, so it is the latest; from then on people hear of full ones alone.
 */
export function markOf(tag: string, out: readonly string[]): Mark {
  const others = out.filter((other) => RELEASE_TAG.test(other) && other !== tag);
  const full = others.filter((other) => !isBeta(other));
  if (isBeta(tag) && full.length > 0) return { prerelease: true, latest: false };
  const beside = isBeta(tag) ? others : full;
  return { prerelease: false, latest: beside.every((other) => isNewer(tag, other)) };
}
