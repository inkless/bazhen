/** A window high enough for a hundred rows. */
const ROOM_PX = 4_000;

/**
 * Gives every element and the window room, as a page with no layout has none and a tree draws only
 * the rows in sight. Answers how to take it back.
 */
export function treeRoom(): () => void {
  const sizes = ["clientWidth", "clientHeight"] as const;
  const before = sizes.map((size) => Object.getOwnPropertyDescriptor(HTMLElement.prototype, size));
  for (const size of sizes) {
    Object.defineProperty(HTMLElement.prototype, size, { configurable: true, get: () => ROOM_PX });
  }
  const { innerHeight } = window;
  Object.defineProperty(window, "innerHeight", { configurable: true, value: ROOM_PX });
  return () => {
    for (const [i, size] of sizes.entries()) {
      const was = before[i];
      if (was === undefined) Reflect.deleteProperty(HTMLElement.prototype, size);
      else Object.defineProperty(HTMLElement.prototype, size, was);
    }
    Object.defineProperty(window, "innerHeight", { configurable: true, value: innerHeight });
  };
}
