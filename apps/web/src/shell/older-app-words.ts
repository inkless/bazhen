const RELEASE = /^(\d+)\.(\d+)\.(\d+)(?:-beta\.(\d+))?$/;

/** The numbers of a release, the last one its beta's; null for a build that is none. */
function numbersOf(version: string): readonly number[] | null {
  const found = RELEASE.exec(version);
  // What a beta is of comes after all its betas.
  return found && found.slice(1).map((part: string | undefined) => Number(part ?? Infinity));
}

/** Whether the release `app` came before the release `bazhen`. A build that is no release never did. */
export function isOlder(app: string, bazhen: string): boolean {
  const [one, other] = [numbersOf(app), numbersOf(bazhen)];
  if (one === null || other === null) return false;
  const at = one.findIndex((number, n) => number !== other[n]);
  return at >= 0 && (one[at] ?? 0) < (other[at] ?? 0);
}

/** Where the files of the release `version` are, the app's among them. */
export const releasePage = (version: string): string =>
  `https://github.com/inkless/bazhen/releases/tag/v${version}`;
