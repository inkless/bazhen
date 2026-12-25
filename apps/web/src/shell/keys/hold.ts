import type { AppKeyPage } from "./listen.ts";

/** How long Mod alone is down before it counts as held, past the longest a chord takes to press. */
export const HOLD_MS = 800;

interface KeyPress extends Event {
  readonly key: string;
  readonly ctrlKey?: boolean;
  readonly shiftKey?: boolean;
  readonly altKey?: boolean;
  readonly metaKey?: boolean;
  readonly repeat?: boolean;
}

const isKey = (event: Event): event is KeyPress => "key" in event;

const MODIFIERS = ["ctrl", "shift", "alt", "meta"] as const;

/**
 * Tells `onHeld` when Mod alone has been down for `HOLD_MS`, and when that ends: as it goes up, at
 * any other key or press of the pointer, or as the window loses focus, as the key then goes up
 * where the page isn't told. Another key pressed with Mod rules it out until all of Mod is let go of and pressed again.
 * Returns the stop.
 */
export function listenForHold(
  { window, modalOpen }: Pick<AppKeyPage, "window" | "modalOpen">,
  apple: boolean,
  onHeld: (held: boolean) => void,
): () => void {
  const keys: ReadonlySet<string> = new Set(apple ? ["Meta"] : ["Control", "Shift"]);
  const wanted = apple ? "meta" : "ctrl+shift";
  let timer: ReturnType<typeof setTimeout> | undefined;
  let isHeld = false;
  /** Whether another key went down since Mod's first did. */
  let isSpoiled = false;
  const end = () => {
    clearTimeout(timer);
    if (isHeld) onHeld(false);
    isHeld = false;
  };
  const down = (event: Event) => {
    if (!isKey(event) || event.repeat === true) return;
    end();
    const held = MODIFIERS.filter((modifier) => event[`${modifier}Key`] === true);
    if (!keys.has(event.key)) {
      isSpoiled = true;
      return;
    }
    if (held.length === 1) isSpoiled = false;
    if (isSpoiled || held.join("+") !== wanted) return;
    timer = setTimeout(() => {
      if (modalOpen()) return;
      isHeld = true;
      onHeld(true);
    }, HOLD_MS);
  };
  const up = (event: Event) => {
    if (isKey(event) && keys.has(event.key)) end();
  };
  /** The capture sees what loses focus inside the page too. */
  const left = (event: Event) => {
    if (event.target === window) end();
  };
  const listeners = [
    ["keydown", down],
    ["keyup", up],
    ["pointerdown", end],
    ["blur", left],
  ] as const;
  for (const [type, listener] of listeners) {
    window.addEventListener(type, listener, { capture: true });
  }
  return () => {
    clearTimeout(timer);
    for (const [type, listener] of listeners) {
      window.removeEventListener(type, listener, { capture: true });
    }
  };
}
