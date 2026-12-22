/** Finger travel past this is a swipe, which scrolls; a tap moves less. */
const TAP_SLOP_PX = 10;

/** What takeover reads of the view: its box, and the events it hears. */
type Surface = EventTarget &
  Pick<
    HTMLElement,
    | "addEventListener"
    | "removeEventListener"
    | "getBoundingClientRect"
    | "clientLeft"
    | "clientTop"
    | "clientWidth"
    | "clientHeight"
  >;

/**
 * Calls `engage` when the user engages this view (foundation-design §4.3): a click, a tap, focus
 * moving into it, or the window gaining focus. A view whose page already has focus gets no focus
 * event when the user switches back to it, hence the click and the window. A swipe is not a
 * tap: a phone watching a laptop scrolls without taking the lease, which would reflow the TUI to
 * the phone's width.
 *
 * Calls `focus` for a primary mouse press on the view that xterm.js didn't take: it takes only
 * those on its own screen, and a tap's press comes after its touch engaged, when the terminal may
 * already have shrunk to this view's size and left the finger over none of it. Returns the
 * teardown.
 */
export function attachTakeover(
  element: Surface,
  engage: () => void,
  focus: () => void,
): () => void {
  let touchStart: { x: number; y: number } | null = null;
  const onScrollbar = (event: MouseEvent) => {
    const bounds = element.getBoundingClientRect();
    return (
      event.clientX >= bounds.left + element.clientLeft + element.clientWidth ||
      event.clientY >= bounds.top + element.clientTop + element.clientHeight ||
      (event.target instanceof Element && event.target.closest(".scrollbar") !== null)
    );
  };
  const down = (event: PointerEvent) => {
    if (onScrollbar(event)) return;
    if (event.pointerType !== "touch") engage();
    else touchStart = { x: event.clientX, y: event.clientY };
  };
  const up = (event: PointerEvent) => {
    if (event.pointerType !== "touch" || touchStart === null) return;
    const travel = Math.hypot(event.clientX - touchStart.x, event.clientY - touchStart.y);
    touchStart = null;
    if (travel < TAP_SLOP_PX) engage();
  };
  const cancel = () => (touchStart = null);
  const pressed = (event: MouseEvent) => {
    if (event.button !== 0 || event.defaultPrevented || onScrollbar(event)) return;
    // The browser would otherwise move focus to whatever around the view can take it.
    event.preventDefault();
    focus();
  };
  element.addEventListener("pointerdown", down);
  element.addEventListener("pointerup", up);
  element.addEventListener("pointercancel", cancel);
  element.addEventListener("mousedown", pressed);
  const focused = (event: FocusEvent) => {
    if (event.target !== element) engage();
  };
  element.addEventListener("focusin", focused);
  const windowFocused = () => {
    if (document.activeElement !== element) engage();
  };
  window.addEventListener("focus", windowFocused);
  return () => {
    element.removeEventListener("pointerdown", down);
    element.removeEventListener("pointerup", up);
    element.removeEventListener("pointercancel", cancel);
    element.removeEventListener("mousedown", pressed);
    element.removeEventListener("focusin", focused);
    window.removeEventListener("focus", windowFocused);
  };
}
