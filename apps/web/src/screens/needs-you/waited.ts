/** How long something opened at `openedAt` has waited by `now`, in its largest whole unit. */
export function waited(openedAt: string, now: number): string {
  const minutes = Math.floor((now - Date.parse(openedAt)) / 60_000);
  if (minutes < 1) return "now";
  if (minutes < 60) return `${minutes} min`;
  const hours = Math.floor(minutes / 60);
  return hours < 24 ? `${hours} h` : `${Math.floor(hours / 24)} d`;
}
