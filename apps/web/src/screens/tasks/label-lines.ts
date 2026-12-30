/** Where a label lies: of what `getBoundingClientRect` answers, what tells its line. */
type Place = Pick<DOMRect, "top" | "right" | "height">;

/**
 * How many of the labels at `places`, each after the one before, are on the first `lines` lines with
 * room for `button` after them, in a box that ends at `end`: all of them where they need no more
 * lines, and one at least.
 */
export function labelsOn(
  places: readonly Place[],
  lines: number,
  end: number,
  button: number,
): number {
  const starts: number[] = [];
  const line = places.map(({ top, height }) => {
    const last = starts.at(-1);
    if (last === undefined || top - last > height / 2) starts.push(top);
    return starts.length;
  });
  if (starts.length <= lines) return places.length;
  const cut = line.findIndex((n) => n > lines);
  const last = places[cut - 1];
  const isFull = last !== undefined && end - last.right < button;
  return Math.max(1, isFull ? cut - 1 : cut);
}

/**
 * Tells how many of the labels in `box`, the elements `selector` finds, fit as {@link labelsOn}
 * counts, now and each time the box changes its size.
 */
export function watchLabels(
  box: HTMLElement,
  selector: string,
  lines: number,
  button: number,
  tell: (fit: number) => void,
): () => void {
  const measure = () => {
    const labels = [...box.querySelectorAll<HTMLElement>(selector)];
    const were = labels.map((label) => label.hidden);
    for (const label of labels) label.hidden = false;
    const places = labels.map((label) => label.getBoundingClientRect());
    const { right } = box.getBoundingClientRect();
    for (const [i, label] of labels.entries()) label.hidden = were[i] ?? false;
    tell(labelsOn(places, lines, right, button));
  };
  measure();
  const resized = new ResizeObserver(measure);
  resized.observe(box);
  return () => resized.disconnect();
}
