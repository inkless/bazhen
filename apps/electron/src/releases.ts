const RELEASE = /^(\d+)\.(\d+)\.(\d+)(?:-beta\.(\d+))?$/;

/** The numbers of a release, the last one its beta's; null for a build that is none. */
function numbersOf(version: string): readonly number[] | null {
  const found = RELEASE.exec(version);
  // What a beta is of comes after all its betas.
  return found && found.slice(1).map((part: string | undefined) => Number(part ?? Infinity));
}

/** Whether the release `one` came before the release `other`. A build that is no release never did. */
export function isOlder(one: string, other: string): boolean {
  const [first, second] = [numbersOf(one), numbersOf(other)];
  if (first === null || second === null) return false;
  const at = first.findIndex((number, n) => number !== second[n]);
  return at >= 0 && (first[at] ?? 0) < (second[at] ?? 0);
}
