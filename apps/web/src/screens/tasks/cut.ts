/** Tells whether `box` shows less than all of `text`, now and each time either changes its size. */
export function watchCut(
  box: HTMLElement,
  text: HTMLElement,
  tell: (isCut: boolean) => void,
): () => void {
  const measure = () => tell(box.scrollHeight > box.clientHeight);
  measure();
  const resized = new ResizeObserver(measure);
  resized.observe(box);
  resized.observe(text);
  return () => resized.disconnect();
}
