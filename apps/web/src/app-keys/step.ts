/**
 * The id `by` steps to from `current` in `ids`, round from either end to the other. From none, or
 * from one no longer in the list, it is the first going on and the last going back.
 */
export function stepThrough(
  ids: readonly string[],
  current: string | null,
  by: 1 | -1,
): string | undefined {
  const at = current === null ? -1 : ids.indexOf(current);
  if (at < 0) return by === 1 ? ids[0] : ids.at(-1);
  return ids[(at + by + ids.length) % ids.length];
}
