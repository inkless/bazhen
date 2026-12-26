/** The keys that go from one thing to the next: Tab, and those that step through a list. */
const STEPS: ReadonlySet<string> = new Set([
  "Tab",
  "ArrowUp",
  "ArrowDown",
  "ArrowLeft",
  "ArrowRight",
  "Home",
  "End",
  "j",
  "k",
]);

const MODIFIERS: ReadonlySet<string> = new Set(["Control", "Alt", "AltGraph", "Meta", "Shift"]);

/**
 * Says on `root`, as `data-focus-ring`, whether ui.css draws the focus ring, until the returned
 * stop. The browser's `:focus-visible` counts any key, so a shortcut or an Escape would ring what
 * it lands on. The ring is drawn once a key of STEPS has moved focus, and goes at the next click or
 * shortcut. A Tab typed in a terminal, or an arrow in a field, moves no focus.
 */
export function followFocusRing({
  window,
  root,
}: {
  readonly window: Window;
  readonly root: HTMLElement;
}): () => void {
  const following = new AbortController();
  const how = { capture: true, signal: following.signal };
  let stepping = false;
  const hide = () => {
    stepping = false;
    root.removeAttribute("data-focus-ring");
  };
  const keyDown = ({ key, ctrlKey, altKey, metaKey }: KeyboardEvent) => {
    stepping = false;
    if (MODIFIERS.has(key)) return;
    if (ctrlKey || altKey || metaKey) hide();
    else stepping = STEPS.has(key);
  };
  const keyUp = () => {
    stepping = false;
  };
  const focusIn = () => {
    if (stepping) root.setAttribute("data-focus-ring", "");
  };
  window.addEventListener("keydown", keyDown, how);
  window.addEventListener("keyup", keyUp, how);
  window.addEventListener("focusin", focusIn, how);
  window.addEventListener("pointerdown", hide, how);
  return () => {
    following.abort();
    hide();
  };
}
