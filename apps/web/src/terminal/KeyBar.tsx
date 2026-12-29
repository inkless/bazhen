import { Button, IconButton } from "@bazhen/web-ui/Button.tsx";
import { ToggleButton } from "@bazhen/web-ui/ToggleButton.tsx";
import { Toolbar } from "@bazhen/web-ui/Toolbar.tsx";
import { type Ref, useSyncExternalStore } from "react";
import { type BarKey, wantsKeyBar } from "./bar-keys.ts";

interface Key {
  readonly key: BarKey;
  readonly label: string;
  readonly name?: string;
}

const BEFORE_CTRL: readonly Key[] = [
  { key: "escape", label: "Esc" },
  { key: "tab", label: "Tab" },
];

/** Those that answer a prompt come first: a phone shows no more without scrolling. */
const AFTER_CTRL: readonly Key[] = [
  { key: "up", label: "↑", name: "Up arrow" },
  { key: "down", label: "↓", name: "Down arrow" },
  { key: "enter", label: "⏎", name: "Enter" },
  { key: "newline", label: "⇧⏎", name: "Newline" },
  { key: "left", label: "←", name: "Left arrow" },
  { key: "right", label: "→", name: "Right arrow" },
];

interface KeyBarProps {
  /** Whether Ctrl is held for the next key. */
  readonly ctrl: boolean;
  readonly onPress: (key: BarKey) => void;
  readonly onCtrl: (held: boolean) => void;
  readonly onCopyText: () => void;
  /** The Copy text that is there while the keyboard is down. */
  readonly copyButton?: Ref<HTMLButtonElement>;
}

/** The keys a phone's or an iPad's keyboard lacks, typed as if on it. */
export function KeyBar({ ctrl, onPress, onCtrl, onCopyText, copyButton = null }: KeyBarProps) {
  // Pressing a key mustn't move focus off the terminal, or a phone closes its soft keyboard.
  const button = ({ key, label, name }: Key) => (
    <Button
      key={key}
      preventFocusOnPress
      {...(name !== undefined && { "aria-label": name })}
      onPress={() => onPress(key)}
    >
      {label}
    </Button>
  );
  return (
    <div className="key-bar">
      <Toolbar label="Terminal keys">
        <div className="key-bar-keys">
          {BEFORE_CTRL.map(button)}
          <ToggleButton preventFocusOnPress isSelected={ctrl} onChange={onCtrl}>
            Ctrl
          </ToggleButton>
          {AFTER_CTRL.map(button)}
          {/* While the keyboard is up, and last, so that no key moves for it. */}
          <IconButton icon="copy" aria-label="Copy text" preventFocusOnPress onPress={onCopyText} />
        </div>
        {/* Safari's own Done is on an accessory bar that may not show; this does the same. */}
        <Button preventFocusOnPress aria-label="Close keyboard" onPress={closeKeyboard}>
          ⌄
        </Button>
        {/* In its place while the keyboard is down, so the two never take room from the keys. It
            takes focus: given back to the terminal as the sheet closes, it could open the keyboard. */}
        <IconButton ref={copyButton} icon="copy" aria-label="Copy text" onPress={onCopyText} />
      </Toolbar>
    </div>
  );
}

/** Takes focus off the terminal, which closes the soft keyboard. */
function closeKeyboard(): void {
  if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
}

const onPointer = (changed: () => void) => {
  const query = matchMedia("(pointer: coarse)");
  query.addEventListener("change", changed);
  return () => query.removeEventListener("change", changed);
};

/** Whether this device's keyboard lacks the bar's keys. */
export const useWantsKeyBar = (): boolean =>
  useSyncExternalStore(onPointer, () =>
    wantsKeyBar({
      coarse: matchMedia("(pointer: coarse)").matches,
      maxTouchPoints: navigator.maxTouchPoints,
      userAgent: navigator.userAgent,
    }),
  );
