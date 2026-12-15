/** Which shard of how many a run is, as Playwright's config gives it. */
export interface Shard {
  current: number;
  total: number;
}

/**
 * Why a run of `tests` tests, as `shard` of the suite or unsharded, fails though none of its tests
 * did; `undefined` when it doesn't. Playwright passes a shard dealt no tests, and deals each file
 * whole by where its first test falls in the count, so one large file can leave a shard nothing to
 * run. An unsharded run with no tests it fails itself.
 */
export function emptyShard(shard: Shard | null, tests: number): string | undefined {
  if (shard === null || tests > 0) return undefined;
  return `shard ${String(shard.current)} of ${String(shard.total)} was dealt no tests, so it checked nothing`;
}
