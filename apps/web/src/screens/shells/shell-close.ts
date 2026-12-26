import type { ShellRow } from "../../subjects/shells.ts";
import type { OpenShell } from "./notice.ts";
import type { ShellOffer, Standing } from "./standing.ts";

/** An open shell, with what runs in it, which a close would end. */
export type ClosableShell = OpenShell & Pick<ShellRow, "foreground">;

/** What closing a shell does. */
export type ShellClose =
  | { readonly by: "offer"; readonly offer: "force-close" | "dismiss" }
  /** Closed at once, with nothing running, or asked about first for `program`. */
  | { readonly by: "close"; readonly program: string | null }
  | { readonly by: "nothing" };

/** Whether an offer on a shell's notice closes it, rather than opening one in its place. */
export const closes = (offer: ShellOffer) => offer === "force-close" || offer === "dismiss";

/** How a close ends `shell`, by how it stands: the offer that ends it, or a close. */
export function shellClose(
  { state, foreground }: Pick<ClosableShell, "state" | "foreground">,
  { offers }: Pick<Standing, "offers">,
): ShellClose {
  for (const offer of ["force-close", "dismiss"] as const) {
    if (offers.includes(offer)) return { by: "offer", offer };
  }
  if (state === "closing") return { by: "nothing" };
  return { by: "close", program: foreground?.command ?? null };
}
