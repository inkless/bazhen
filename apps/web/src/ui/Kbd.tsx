import { Keyboard } from "react-aria-components";
import { isApple } from "../terminal/keymap.ts";
import { chordLabel } from "./chord.ts";

export type KbdProps = {
  /** As key maps write chords: `mod+k`, `ctrl+shift+enter`. */
  chord: string;
  /** Draw it for Apple's keyboards; the device's own, unless a list offers both. */
  apple?: boolean | undefined;
};

/**
 * A key or chord, as a `kbd`. The glyphs are hidden from screen readers, which read the words
 * beside them ("Control Shift K") instead: a `kbd` has no role, so it can't take an `aria-label`.
 * Inside a menu item it is that item's shortcut.
 */
export function Kbd({ chord, apple = isApple(navigator.userAgent) }: KbdProps) {
  const { shown, spoken } = chordLabel(chord, apple);
  return (
    <Keyboard className="kbd">
      <span aria-hidden="true">{shown}</span>
      <span className="visually-hidden">{spoken}</span>
    </Keyboard>
  );
}
