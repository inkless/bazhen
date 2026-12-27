import type { Page } from "@playwright/test";

/** The edge that resizes a panel at the right of a terminal. */
export const edgeOf = (page: Page, panel: "Changes" | "Details") =>
  page.getByRole("separator", { name: `Width of ${panel}` });

/** Presses the edge, moves the pointer to each x of `path` from there in `steps` moves, and lets it go. */
export async function dragEdge(
  page: Page,
  panel: "Changes" | "Details",
  path: readonly number[],
  steps: number,
) {
  const box = await edgeOf(page, panel).boundingBox();
  const at = { x: (box?.x ?? 0) + (box?.width ?? 0) / 2, y: 450 };
  await page.mouse.move(at.x, at.y);
  await page.mouse.down();
  for (const by of path) await page.mouse.move(at.x + by, at.y, { steps });
  return { letGo: () => page.mouse.up() };
}
