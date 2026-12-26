import type { ClosableShell } from "../shells/shell-close.ts";

/** A shell opened beside an agent, as the dock draws it. */
export type DockedShell = ClosableShell;

/** What each shell's tab is called, by id: its label, numbered from the second of the same. */
export function tabNames(
  shells: readonly Pick<DockedShell, "id" | "label">[],
): Map<string, string> {
  const seen = new Map<string, number>();
  return new Map(
    shells.map(({ id, label }) => {
      const nth = (seen.get(label) ?? 0) + 1;
      seen.set(label, nth);
      return [id, nth === 1 ? label : `${label} (${nth})`];
    }),
  );
}

/** The shell shown: the one `picked`, or the first when that is none of them. */
export const shownShell = <Row extends { readonly id: string }>(
  shells: readonly Row[],
  picked: string | null,
): Row | undefined => shells.find(({ id }) => id === picked) ?? shells[0];
