import type { ReactElement } from "react";
import {
  Menu as AriaMenu,
  MenuItem,
  MenuTrigger,
  Popover,
  Separator,
  Text,
  type PopoverProps,
} from "react-aria-components";
import { canonical } from "./keys.ts";
import { Icon } from "./Icon.tsx";
import type { IconName } from "./icons.generated.tsx";
import { Kbd } from "./Kbd.tsx";

export type MenuAction = {
  readonly id: string;
  readonly label: string;
  readonly icon?: IconName;
  /**
   * The key that does the same from anywhere, as key maps write chords. One an app's key map
   * refuses, as a daemon of another version may serve, leaves the item without it.
   */
  readonly chord?: string;
  readonly description?: string;
  readonly isDisabled?: boolean;
};

/** An item, or a line between groups of them; a line needs an id of its own, as an item does. */
export type MenuEntry = MenuAction | { readonly separator: true; readonly id: string };

export type MenuProps = {
  /** A Button from this directory; the menu is named by it. */
  trigger: ReactElement;
  items: readonly MenuEntry[];
  onAction?: (id: string) => void;
  placement?: PopoverProps["placement"];
  /** Open from the first draw, as a story shows it. */
  defaultOpen?: boolean;
  /** Draw chords for Apple's keyboards; the device's own by default. */
  apple?: boolean;
};

const isSeparator = (entry: MenuEntry): entry is Extract<MenuEntry, { separator: true }> =>
  "separator" in entry;

/**
 * A short list of actions, anchored to a button; to choose one of a list there is `Select`. React Aria moves focus
 * through it with the arrows and by typing an item's first letters, picks with Enter, and closes
 * with Escape, giving focus back to the trigger.
 */
export function Menu({
  trigger,
  items,
  onAction,
  placement = "bottom start",
  defaultOpen = false,
  apple,
}: MenuProps) {
  return (
    <MenuTrigger defaultOpen={defaultOpen}>
      {trigger}
      <Popover placement={placement} offset={4} className="popover">
        <AriaMenu
          className="menu"
          onAction={(key) => {
            if (typeof key === "string") onAction?.(key);
          }}
        >
          {items.map((entry) =>
            isSeparator(entry) ? (
              <Separator key={entry.id} className="menu-separator" />
            ) : (
              <MenuItem
                key={entry.id}
                id={entry.id}
                textValue={entry.label}
                isDisabled={entry.isDisabled ?? false}
                className="menu-item"
              >
                {entry.icon !== undefined && <Icon name={entry.icon} size="sm" />}
                <span className="menu-item-text">
                  <Text slot="label" className="menu-item-label">
                    {entry.label}
                  </Text>
                  {entry.description !== undefined && (
                    <Text slot="description" className="menu-item-description">
                      {entry.description}
                    </Text>
                  )}
                </span>
                {entry.chord !== undefined && canonical(entry.chord, "app") !== null && (
                  <Kbd chord={entry.chord} apple={apple} />
                )}
              </MenuItem>
            ),
          )}
        </AriaMenu>
      </Popover>
    </MenuTrigger>
  );
}
