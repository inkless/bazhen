import type { ShellRow } from "../../subjects/agent.ts";
import type { OpenShell } from "../shells/notice.ts";
import type { ShellOffer, Standing } from "../shells/standing.ts";

/** A shell opened beside an agent, as the dock draws it. */
export type DockedShell = OpenShell & Pick<ShellRow, "foreground">;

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

/** What closing a tab does to its shell. */
export type TabClose =
  | { readonly by: "offer"; readonly offer: "force-close" | "dismiss" }
  /** Closed at once, with nothing running, or asked about first for `program`. */
  | { readonly by: "close"; readonly program: string | null }
  | { readonly by: "nothing" };

/** Whether an offer on a shell's notice closes it, rather than opening one in its place. */
export const closes = (offer: ShellOffer) => offer === "force-close" || offer === "dismiss";

/** How a tab's close ends `shell`, by how it stands: the offer that ends it, or a close. */
export function tabClose(
  { state, foreground }: Pick<DockedShell, "state" | "foreground">,
  { offers }: Pick<Standing, "offers">,
): TabClose {
  for (const offer of ["force-close", "dismiss"] as const) {
    if (offers.includes(offer)) return { by: "offer", offer };
  }
  if (state === "closing") return { by: "nothing" };
  return { by: "close", program: foreground?.command ?? null };
}
