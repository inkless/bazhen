import type { Key, KeyboardEvent, ReactNode, SyntheticEvent } from "react";
import { Tab, TabList, TabPanel, Tabs as AriaTabs } from "react-aria-components";
import { Button } from "./Button.tsx";
import { Icon } from "./Icon.tsx";

export interface TabItem {
  readonly id: string;
  readonly label: ReactNode;
  /** The label in words, for a tab that closes: its close is named by it. */
  readonly name?: string;
  /** False for a tab that can't be closed now, where the others can. */
  readonly closes?: boolean;
}

export interface TabsProps {
  label: string;
  /** Each tab, and what it shows. */
  items: readonly TabItem[];
  /** The selected tab; one that is no tab's, as with none at all, selects nothing. */
  selected: string;
  onSelect: (id: string) => void;
  /** `vertical` for tabs drawn one under another, which the up and down arrows then move between. */
  orientation?: "horizontal" | "vertical";
  /** A press of a tab, by a pointer or Enter, the selected one too: to go to what it shows. */
  onOpen?: ((id: string) => void) | undefined;
  /** Closes a tab, by its × or by Delete on it. Without it, tabs don't close. */
  onClose?: ((id: string, by: "press" | "key") => void) | undefined;
  /** Controls after the tabs, on the same row. */
  actions?: ReactNode;
  children?: ReactNode;
}

/** Keeps a press on a tab's × from selecting the tab. */
const keep = (event: SyntheticEvent) => event.stopPropagation();

/** Brings a tab into view in a row that pans, once it is drawn or selected. */
const show = (tab: HTMLElement | null) => {
  tab?.scrollIntoView({ block: "nearest", inline: "nearest" });
};

/**
 * Tabs over a list, one panel for the selected one: arrow keys move between tabs, Home and End
 * jump, and the panel follows. Only the selected tab's panel is drawn, so a hidden terminal never
 * streams.
 *
 * A tab may hold no button, so its × is for a pointer alone: Delete closes the selected tab, and
 * a screen reader finds the selected tab's close as a button after the list.
 */
export function Tabs({
  label,
  items,
  selected,
  onSelect,
  orientation = "horizontal",
  onOpen,
  onClose,
  actions,
  children,
}: TabsProps) {
  const canClose = (item: TabItem | undefined) => onClose !== undefined && item?.closes !== false;
  // An empty list would still take focus.
  const list = items.length > 0 && (
    <TabList aria-label={label} className="tab-list">
      {items.map((item) => (
        <Tab
          key={item.id}
          id={item.id}
          ref={item.id === selected ? show : null}
          className="tab"
          onPress={() => onOpen?.(item.id)}
        >
          {item.label}
          {canClose(item) && (
            <span
              aria-hidden="true"
              className="tab-close"
              onPointerDown={keep}
              onClick={(event) => {
                keep(event);
                // The next tab's × may have moved under a double click.
                if (event.detail <= 1) onClose?.(item.id, "press");
              }}
            >
              <Icon name="x" />
            </span>
          )}
        </Tab>
      ))}
    </TabList>
  );
  const current = items.find((item) => item.id === selected);
  const onKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    // Held down, it would close each tab focus moves on to.
    if (event.key !== "Delete" || event.repeat || !(event.target instanceof Element)) return;
    const id = event.target.closest("[role=tab]")?.getAttribute("data-key");
    const item = items.find((one) => one.id === id);
    // Focus may be on another tab, as after a close: what goes is always the one shown.
    if (item !== undefined && id !== selected) {
      event.currentTarget.querySelector<HTMLElement>("[role=tab][aria-selected=true]")?.focus();
      return;
    }
    if (item !== undefined && canClose(item)) onClose?.(item.id, "key");
  };
  return (
    <AriaTabs
      className="tabs"
      orientation={orientation}
      selectedKey={selected}
      onSelectionChange={(key: Key) => onSelect(String(key))}
    >
      {onClose === undefined && actions === undefined ? (
        list
      ) : (
        <div className="tab-bar" role="presentation" onKeyDown={onKeyDown}>
          {list}
          {current !== undefined && canClose(current) && (
            <span className="tab-close-named">
              <Button size="sm" variant="quiet" onPress={() => onClose?.(current.id, "press")}>
                {`Close ${current.name ?? current.id}`}
              </Button>
            </span>
          )}
          {actions}
        </div>
      )}
      {items.length > 0 && (
        <TabPanel id={selected} className="tab-panel">
          {children}
        </TabPanel>
      )}
    </AriaTabs>
  );
}
