/**
 * How far to scroll a sheet to rest at the window's edge it slides from, or to be wholly past
 * it. React Aria names that edge in `data-position`, already mirrored for right to left. A margin
 * on that edge is where it rests, as a drawer beside a strip that stays in view does. At rest it
 * may be a fraction of a pixel short.
 */
export function toEdge(sheet: HTMLElement, way: "in" | "out"): { left: number; top: number } {
  const box = sheet.getBoundingClientRect();
  const style = getComputedStyle(sheet);
  const margin = (side: "left" | "right" | "top" | "bottom") =>
    Number.parseFloat(style.getPropertyValue(`margin-${side}`)) || 0;
  const position = sheet.dataset["position"];
  if (position === "left") {
    return { left: way === "in" ? box.left - margin("left") : box.right, top: 0 };
  }
  if (position === "right") {
    const left = way === "in" ? box.right + margin("right") : box.left;
    return { left: left - window.innerWidth, top: 0 };
  }
  if (position === "top") {
    return { left: 0, top: way === "in" ? box.top - margin("top") : box.bottom };
  }
  const top = way === "in" ? box.bottom + margin("bottom") : box.top;
  return { left: 0, top: top - window.innerHeight };
}
