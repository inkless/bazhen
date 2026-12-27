import { createContext, Fragment, type Key, type ReactNode, type SyntheticEvent, use } from "react";
import {
  type CollectionRenderer,
  CollectionRendererContext,
  DefaultCollectionRenderer,
  Tab,
  TabList,
  TabPanel,
  Tabs as AriaTabs,
} from "react-aria-components";
import { Button } from "./Button.tsx";
import { Icon } from "./Icon.tsx";

export interface TabItem {
  readonly id: string;
  readonly label: ReactNode;
  /** The label in words, for a tab that closes: its close is named by it. */
  readonly name?: string;
  /** False for a tab that can't be closed now, where the others can. */
  readonly closes?: boolean;
  /** Set for the last tab where it stays at the row's end, after the controls, as the others pan. */
  readonly isApart?: boolean;
}

export interface TabsProps {
  label: string;
  /** Each tab, and what it shows. */
  items: readonly TabItem[];
  /** The selected tab; one that is no tab's, as with none at all, selects nothing. */
  selected: string;
  /** The tab an arrow or a press moves to. Without it an arrow only moves focus. */
  onSelect?: ((id: string) => void) | undefined;
  /** A press of a tab, by a pointer or Enter, the selected one too: to go to what it shows. */
  onOpen?: ((id: string) => void) | undefined;
  /** Closes a tab. Without it, tabs don't close. */
  onClose?: ((id: string) => void) | undefined;
  /** Controls after the tabs, on the same row. */
  actions?: ReactNode;
  children?: ReactNode;
}

/** Keeps a press on a tab's × from selecting the tab. */
const keep = (event: SyntheticEvent) => event.stopPropagation();

/** Keeps the selected tab in view in a row that pans, as it is drawn or selected and as the row is resized. */
const show = (tab: HTMLElement | null) => {
  const pan = () => tab?.scrollIntoView({ block: "nearest", inline: "nearest" });
  pan();
  const row = tab?.parentElement;
  if (!row) return undefined;
  const observer = new ResizeObserver(pan);
  observer.observe(row);
  return () => observer.disconnect();
};

/** The tab that stays at the row's end. */
const ApartContext = createContext<string | undefined>(undefined);

/** Draws the tabs that pan in a row of their own, and after it the one that stays. */
const apart: CollectionRenderer = {
  ...DefaultCollectionRenderer,
  CollectionRoot: function Apart({ collection }) {
    const last = use(ApartContext);
    const tabs = [...collection].map((node) => ({
      isLast: node.key === last,
      tab: <Fragment key={node.key}>{node.render?.(node)}</Fragment>,
    }));
    return (
      <>
        <div className="tab-list" role="presentation">
          {tabs.filter(({ isLast }) => !isLast).map(({ tab }) => tab)}
        </div>
        {tabs.filter(({ isLast }) => isLast).map(({ tab }) => tab)}
      </>
    );
  },
};

/**
 * Tabs over a list, one panel for the selected one: arrow keys move between tabs, Home and End
 * jump, and the panel follows. Only the selected tab's panel is drawn, so a hidden terminal never
 * streams.
 *
 * A tab may hold no button, so its × is for a pointer alone: the keyboard and a screen reader find
 * the selected tab's close as a button after the list.
 */
export function Tabs({
  label,
  items,
  selected,
  onSelect,
  onOpen,
  onClose,
  actions,
  children,
}: TabsProps) {
  const canClose = (item: TabItem | undefined) => onClose !== undefined && item?.closes !== false;
  const last = items.find(({ isApart }) => isApart === true)?.id;
  const tabs = (
    <TabList aria-label={label} className={last === undefined ? "tab-list" : "tab-list-apart"}>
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
                if (event.detail <= 1) onClose?.(item.id);
              }}
            >
              <Icon name="x" />
            </span>
          )}
        </Tab>
      ))}
    </TabList>
  );
  // An empty list would still take focus.
  const list =
    items.length > 0 &&
    (last === undefined ? (
      tabs
    ) : (
      <ApartContext value={last}>
        <CollectionRendererContext value={apart}>{tabs}</CollectionRendererContext>
      </ApartContext>
    ));
  const current = items.find((item) => item.id === selected);
  return (
    <AriaTabs
      className="tabs"
      selectedKey={selected}
      onSelectionChange={(key: Key) => onSelect?.(String(key))}
    >
      {onClose === undefined && actions === undefined ? (
        list
      ) : (
        <div className="tab-bar" role="presentation">
          {list}
          {current !== undefined && canClose(current) && (
            <span className="tab-close-named">
              <Button size="sm" variant="quiet" onPress={() => onClose?.(current.id)}>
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
