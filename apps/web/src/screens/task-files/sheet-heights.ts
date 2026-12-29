/** How high the answers' sheet stands over the page: a bar at its foot, the decision at hand, or all. */
export type Height = "low" | "half" | "full";

export const HEIGHTS: readonly Height[] = ["low", "half", "full"];

/** The low sheet's height, in px. */
export const LOW = 66;
/** What the full sheet leaves of the page, in px, so that it is seen to stand over one. */
const LEFT = 10;
/** The most of the room the half sheet takes: the page is read above it. */
const MOST_HALF = 0.62;

/** The sheet's own height, and how far down it stands at each of its heights, in px. */
export interface Stops {
  readonly block: number;
  readonly down: Readonly<Record<Height, number>>;
}

/** The stops of a sheet over a page `room` px high, whose decision at hand is `middle` px high. */
export function stopsIn(room: number, middle: number): Stops {
  const block = Math.max(LOW, room - LEFT);
  const half = Math.min(block, Math.round(room * MOST_HALF), LOW + middle);
  return { block, down: { low: block - LOW, half: block - half, full: 0 } };
}

/** How long a flick carries the sheet on once the finger is gone, in milliseconds. */
const CARRIES_MS = 180;

/** The height a sheet let go of `down` px down goes to, at `speed` px a millisecond. */
export function restsAt({ down }: Stops, at: number, speed: number): Height {
  const aim = at + speed * CARRIES_MS;
  const far = (height: Height) => Math.abs(down[height] - aim);
  return HEIGHTS.reduce((best, height) => (far(height) < far(best) ? height : best));
}

/** The height a press on the handle takes the sheet to: one up, and from the top down again. */
export const afterHandle = (height: Height): Height =>
  height === "low" ? "half" : height === "half" ? "full" : "low";

/**
 * Whether a finger's first move, `right` and `down` px, is the sheet's to follow. Sideways it isn't,
 * nor where the full sheet's own list can scroll that way: it does until its top.
 */
export function isSheets(
  { right, down }: { readonly right: number; readonly down: number },
  { height, scrolled }: { readonly height: Height; readonly scrolled: number | null },
): boolean {
  if (Math.abs(right) > Math.abs(down)) return false;
  return height !== "full" || scrolled === null || (down > 0 && scrolled <= 0);
}
