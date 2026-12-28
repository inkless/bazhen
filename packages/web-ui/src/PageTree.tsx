import { type KeyboardEvent, useCallback, useSyncExternalStore } from "react";
import {
  Button,
  Collection,
  Link,
  ListLayout,
  NavigationTree,
  NavigationTreeItem,
  NavigationTreeItemContent,
  RouterProvider,
  TreeItem,
  TreeItemContent,
  Virtualizer,
} from "react-aria-components";
import { Icon } from "./Icon.tsx";

type Shared = {
  /** Its own in the whole tree. */
  readonly id: string;
  readonly label: string;
  /** Said before the label, as a number a thing goes by. */
  readonly lead?: string;
  /** Said at the row's end, quieter. */
  readonly aside?: string;
};

export type PageTreeRow = Shared &
  (
    | {
        readonly is: "folder";
        /** What is in it, or a note while that isn't known or is nothing: with no row it can't open. */
        readonly rows: readonly PageTreeRow[];
      }
    | { readonly is: "page"; readonly href: string }
    /** A folder that doesn't open. */
    | { readonly is: "off" }
    /** Something to do about the rows before it, as showing more. */
    | { readonly is: "action" }
    /** Words alone, in place of rows. */
    | { readonly is: "note" }
  );

export type PageTreeProps = {
  label: string;
  rows: readonly PageTreeRow[];
  /** The ids of the folders that are open. */
  open: ReadonlySet<string>;
  onOpenChange: (open: ReadonlySet<string>) => void;
  /** The `href` of the page that is open, which is marked. */
  current?: string | null;
  /** A page was picked to be shown in place, by its `href`. */
  onGo: (href: string) => void;
  /** An "action" row was picked, by its id. */
  onAction?: (id: string) => void;
};

/** The height of a row, in px: `size.hit-min` where that is more. */
export const ROW_PX = { fine: 32, coarse: 44 } as const;

const COARSE = "(pointer: coarse)";

function useRowHeight(): number {
  const watch = useCallback((wake: () => void) => {
    const query = matchMedia(COARSE);
    query.addEventListener("change", wake);
    return () => query.removeEventListener("change", wake);
  }, []);
  return useSyncExternalStore(watch, () =>
    matchMedia(COARSE).matches ? ROW_PX.coarse : ROW_PX.fine,
  );
}

/** The keys that go further than a row, which React Aria takes from a row but not from the link in one. */
const FAR: ReadonlySet<string> = new Set(["Home", "End", "PageUp", "PageDown"]);

/**
 * Takes the keys to the tree that React Aria leaves where they are: the arrow into a folder that is
 * open already, which goes to the row below it, and those of `FAR` from a page's link.
 */
function passOn(event: KeyboardEvent) {
  const { key, target, nativeEvent } = event;
  if (!(target instanceof Element)) return;
  const isInto = key === "ArrowRight" && target.getAttribute("aria-expanded") === "true";
  const tree = target.closest("a") === null ? null : target.closest("[role=row]")?.parentElement;
  const to = isInto ? target : FAR.has(key) ? tree : null;
  if (!to) return;
  event.preventDefault();
  event.stopPropagation();
  const { shiftKey, ctrlKey, altKey, metaKey } = nativeEvent;
  const held = { shiftKey, ctrlKey, altKey, metaKey };
  const init = { ...held, key: isInto ? "ArrowDown" : key, bubbles: true, cancelable: true };
  to.dispatchEvent(new KeyboardEvent("keydown", init));
}

/**
 * Pages in their folders, a folder opening in place. One Tab stop: the arrows walk it, open a folder
 * and go into it and out, letters jump. A page's row is a link, so it opens in another tab as any
 * does. Only the rows in sight are drawn, each of one height, inside whatever scrolls it.
 */
export function PageTree({
  label,
  rows,
  open,
  onOpenChange,
  current = null,
  onGo,
  onAction,
}: PageTreeProps) {
  const rowHeight = useRowHeight();
  return (
    <RouterProvider navigate={onGo}>
      <div role="presentation" onKeyDownCapture={passOn}>
        <Virtualizer layout={ListLayout} layoutOptions={{ rowHeight }}>
          <NavigationTree
            aria-label={label}
            className="page-tree"
            items={rows}
            expandedKeys={open}
            onExpandedChange={(keys) => onOpenChange(new Set([...keys].map(String)))}
            selectedRoute={current}
          >
            {(row) => <Row row={row} onAction={onAction} />}
          </NavigationTree>
        </Virtualizer>
      </div>
    </RouterProvider>
  );
}

type RowProps = { row: PageTreeRow; onAction: PageTreeProps["onAction"] };

function Row({ row, onAction }: RowProps) {
  const { id, label, lead } = row;
  const named = { id, textValue: lead === undefined ? label : `${lead} ${label}` };
  if (row.is === "folder") {
    return (
      <NavigationTreeItem {...named} hasChildItems className="page-tree-row">
        <NavigationTreeItemContent>
          {({ isExpanded }) => (
            <div className="page-tree-line">
              <Button slot="chevron" className="page-tree-chevron">
                <Icon name={isExpanded ? "chevron-down" : "chevron-right"} size="sm" />
              </Button>
              <Words row={row} />
            </div>
          )}
        </NavigationTreeItemContent>
        <Collection items={row.rows}>{(one) => <Row row={one} onAction={onAction} />}</Collection>
      </NavigationTreeItem>
    );
  }
  if (row.is === "page") {
    return (
      <NavigationTreeItem {...named} href={row.href} className="page-tree-row">
        <NavigationTreeItemContent>
          <Link className="page-tree-line">
            <Icon name="file-text" size="sm" />
            <Words row={row} />
          </Link>
        </NavigationTreeItemContent>
      </NavigationTreeItem>
    );
  }
  const does = row.is === "action" ? { onAction: () => onAction?.(id) } : { isDisabled: true };
  return (
    <TreeItem {...named} {...does} className="page-tree-row" data-is={row.is}>
      <TreeItemContent>
        <div className="page-tree-line">
          {row.is === "off" && <Icon name="folder" size="sm" />}
          <Words row={row} />
        </div>
      </TreeItemContent>
    </TreeItem>
  );
}

const Words = ({ row: { lead, label, aside } }: { row: PageTreeRow }) => (
  <>
    <span className="page-tree-name">
      {lead !== undefined && <span className="page-tree-lead">{lead}</span>}
      {label}
    </span>
    {aside !== undefined && <span className="page-tree-aside">{aside}</span>}
  </>
);
