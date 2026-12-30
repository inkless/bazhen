import { isApple } from "@bazhen/web-ui/keys.ts";
import type { KeyboardEvent } from "react";

/**
 * Whether `event` is the key that sends what is written: Enter with ⌘ on Apple's keyboards and with
 * Ctrl on the others, alone, and not to an IME as it composes. It isn't the app keys' `mod`, which
 * holds Shift too off Apple's.
 */
export function isSendKey(event: KeyboardEvent): boolean {
  const { isComposing, keyCode } = event.nativeEvent;
  if (event.key !== "Enter" || isComposing || keyCode === 229) return false;
  const { ctrlKey, metaKey } = event;
  const [held, other] = isApple(navigator.userAgent) ? [metaKey, ctrlKey] : [ctrlKey, metaKey];
  return held && !(other || event.altKey || event.shiftKey);
}

/** What a button has that `sendOn` sends from, as Send itself: from any other it does nothing. */
export const SENDS = { "data-sends": "" } as const;

/**
 * Calls `send`, where there is something to send now, as the key that sends is pressed in the element
 * this handles, and once for a held key. It is for the capture phase: a button with focus would take
 * the key for a press of its own. A link keeps it, as it opens a tab there.
 */
export function sendOn(event: KeyboardEvent, send: (() => void) | null): void {
  const { target, currentTarget } = event;
  if (!isSendKey(event) || !(target instanceof HTMLElement)) return;
  // An open list of choices is drawn elsewhere, but React has its keys pass here.
  if (!currentTarget.contains(target) || target.closest("a") !== null) return;
  event.preventDefault();
  event.stopPropagation();
  const button = target.closest("button");
  if (event.repeat || (button !== null && !button.matches("[data-sends]"))) return;
  send?.();
}
