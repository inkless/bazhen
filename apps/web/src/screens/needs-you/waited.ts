/** How long something opened at `openedAt` has waited by `now`, in its largest whole unit. */
export function waited(openedAt: string, now: number): string {
  const minutes = Math.floor((now - Date.parse(openedAt)) / 60_000);
  if (minutes < 1) return "now";
  if (minutes < 60) return `${minutes} min`;
  const hours = Math.floor(minutes / 60);
  return hours < 24 ? `${hours} h` : `${Math.floor(hours / 24)} d`;
}

/** How long before `now` something happened at `at`. */
export function ago(at: string, now: number): string {
  const time = waited(at, now);
  return time === "now" ? "just now" : `${time} ago`;
}

const CLOCK: Intl.DateTimeFormatOptions = { timeStyle: "short" };

/** When an answer nobody gives becomes no, for a person at `now`: it is always within a day. Null
 * once that is past, as on a screen that lost its daemon before it heard how the request ended. */
export function becomesNo(refusesAt: string, now: number): string | null {
  const at = new Date(refusesAt);
  if (at.getTime() <= now) return null;
  const time = new Intl.DateTimeFormat(undefined, CLOCK).format(at);
  const today = at.toDateString() === new Date(now).toDateString();
  return `Becomes “no” at ${time}${today ? "" : " tomorrow"}`;
}
