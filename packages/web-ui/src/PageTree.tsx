import {
  type KeyboardEvent,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useSyncExternalStore,
} from "react";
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
import { bringIntoSight, scrollerOf, topIn } from "./scroller.ts";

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
        /** It is closed with the page that is open in it, so it is marked in that one's place. */
        readonly holdsCurrent?: boolean;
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
  /** While true, what the tree scrolls in is scrolled to each row that comes to be marked, if it isn't in sight. */
  isAtCurrent?: boolean;
  /** A page was picked to be shown in place, by its `href`. */
  onGo: (href: string) => void;
  /** An "action" row was picked, by its id. */
  onAction?: (id: string) => void;
};

/** The height of a row, in px: `size.hit-min` where that is more. */
const ROW_PX = { fine: 32, coarse: 44 } as const;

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

const isMarked = (row: PageTreeRow, current: string | null) =>
  row.is === "page" ? row.href === current : row.is === "folder" && row.holdsCurrent === true;

/** Every row that is drawn, in order. */
const rowsShown = (rows: readonly PageTreeRow[], open: ReadonlySet<string>): PageTreeRow[] =>
  rows.flatMap((row) =>
    row.is === "folder" && open.has(row.id) ? [row, ...rowsShown(row.rows, open)] : [row],
  );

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
  isAtCurrent = false,
  onGo,
  onAction,
}: PageTreeProps) {
  const rowHeight = useRowHeight();
  const box = useRef<HTMLDivElement>(null);
  const drawn = rowsShown(rows, open);
  const at = isAtCurrent ? drawn.findIndex((row) => isMarked(row, current)) : -1;
  const marked = drawn[at]?.id;
  /** The row it was last scrolled to. */
  const shown = useRef<string>(undefined);
  useLayoutEffect(() => {
    if (marked === undefined || shown.current === marked || box.current === null) return;
    shown.current = marked;
    const pane = scrollerOf(box.current);
    if (pane === null) return;
    bringIntoSight(pane, topIn(pane, box.current) + at * rowHeight, rowHeight);
  }, [at, marked, rowHeight]);
  /** The row that something was done about, until others stand in its place. */
  const done = useRef<string>(null);
  const before = useRef(drawn);
  const act = (id: string) => {
    done.current = id;
    onAction?.(id);
  };
  useEffect(() => {
    const id = done.current;
    const instead = drawn[before.current.findIndex((row) => row.id === id)]?.id;
    before.current = drawn;
    if (id === null || instead === undefined || instead === id) return;
    done.current = null;
    const rowOf = (key: string) =>
      box.current?.querySelector<HTMLElement>(`[role=row][data-key="${CSS.escape(key)}"]`);
    // React Aria draws the rows that came once this has been.
    requestAnimationFrame(() => {
      const { activeElement } = document;
      const held = rowOf(id) ?? box.current;
      // It would go on from below them, past every one that came.
      if (activeElement === document.body || held?.contains(activeElement)) rowOf(instead)?.focus();
    });
  });
  return (
    <RouterProvider navigate={onGo}>
      {/* As high as all of its rows from its first draw, so what it is in can be scrolled to any. */}
      <div
        ref={box}
        role="presentation"
        style={{ minBlockSize: drawn.length * rowHeight }}
        onKeyDownCapture={passOn}
      >
        <Virtualizer layout={ListLayout} layoutOptions={{ rowHeight }}>
          <NavigationTree
            aria-label={label}
            className="page-tree"
            items={rows}
            expandedKeys={open}
            onExpandedChange={(keys) => onOpenChange(new Set([...keys].map(String)))}
            selectedRoute={current}
          >
            {(row) => <Row row={row} onAction={act} />}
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
      <NavigationTreeItem
        {...named}
        hasChildItems
        className="page-tree-row"
        data-holds-current={row.holdsCurrent || undefined}
      >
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

const Words = ({ row: { lead, label, aside, ...row } }: { row: PageTreeRow }) => (
  <>
    <span
      className="page-tree-name"
      title={lead === undefined ? label : `${lead} ${label}`}
      aria-current={(row.is === "folder" && row.holdsCurrent) || undefined}
    >
      {lead !== undefined && <span className="page-tree-lead">{lead}</span>}
      {lead !== undefined && " "}
      {label}
    </span>
    {aside !== undefined && <span className="page-tree-aside">{aside}</span>}
  </>
);
