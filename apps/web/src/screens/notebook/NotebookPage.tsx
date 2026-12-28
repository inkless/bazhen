import { Button } from "@bazhen/web-ui/Button.tsx";
import { EmptyState } from "@bazhen/web-ui/EmptyState.tsx";
import { SegmentedControl } from "@bazhen/web-ui/SegmentedControl.tsx";
import { Select } from "@bazhen/web-ui/Select.tsx";
import {
  type ReactNode,
  type RefObject,
  type UIEvent,
  useCallback,
  useLayoutEffect,
  useMemo,
  useRef,
} from "react";
import { Mark } from "../../shell/Mark.tsx";
import { scrollPaneIn } from "../../shell/ScrollPane.tsx";
import type { SizeClass } from "../../shell/Shell.tsx";
import type { OpenedLast as OpenedLastPages } from "../../subjects/notebook-opened.ts";
import type { Shows } from "../../subjects/notebook-view.ts";
import type { Paged } from "../../subjects/paged.ts";
import type { Written } from "../../subjects/written.ts";
import { ListEnd } from "../list/ListEnd.tsx";
import { ListPage } from "../list/ListPage.tsx";
import { ProjectSwitch } from "../list/ProjectSwitch.tsx";
import { WHENS } from "../list/when.ts";
import { stepRows } from "../row-keys.ts";
import type { NotebookChoices } from "./choices.tsx";
import { daysOf } from "./days.ts";
import { ByFolder } from "./ByFolder.tsx";
import { idOf, type Picked, pickedBy, projectsOf } from "./folders.ts";
import { OpenedLast } from "./OpenedLast.tsx";
import { useInSearch } from "./use-in-search.ts";
import { WrittenDays } from "./WrittenDays.tsx";
import "../tasks/tasks.css";
import "./notebook.css";

const KINDS = [
  { id: "any", label: "Everything" },
  { id: "web", label: "Web pages" },
  { id: "text", label: "Notes and text" },
  { id: "picture", label: "Pictures" },
] as const;

const VIEWS = [
  { id: "latest", label: "Latest" },
  { id: "folders", label: "Folders" },
] as const;

/** How many of the last written the page opens with. */
const LATELY = 8;

export type NotebookPageProps = {
  choices: Omit<NotebookChoices, "see" | "searched" | "keepSearched" | "listing" | "list" | "kept">;
  picked: Picked;
  size: SizeClass;
  /** What it shows while nothing is typed and it is narrowed to no kind and no time. */
  shows: Shows;
  onShow: (shows: Shows) => void;
  /** What was written, the last first; left out until it is read. */
  list?: Paged<Written> | undefined;
  onMore: () => void;
  /** The names of the person's projects in their order, null for no project. */
  known: readonly (string | null)[];
  /** The clock the days are named by. */
  now: number;
  /** Whether it isn't known yet which project is picked, so nothing can be searched for. */
  isWaiting?: boolean;
  /** What a search found, in place of what was written; undefined where nothing is typed. */
  results?: ReactNode;
  /** The pages opened last, and what forgets them; left out while they aren't known. */
  opened?: OpenedLastPages | undefined;
  /** Drawn above what was written: what is loading, or what went wrong. */
  children?: ReactNode;
};

/** What the arrows lead to from the search box; in a tree they are its own. */
const ROWS = "a.task-row-title, .folder-row:not([data-off]), .page-tree:not(:focus-within)";

const NO_PROJECT = "No project";
const NO_ROWS: readonly Written[] = [];

/**
 * The notebook: a box that searches what is written, and under it what was written last, or every
 * day, or its folders.
 */
export function NotebookPage({
  choices,
  picked,
  size,
  shows,
  onShow,
  list,
  onMore,
  known,
  now,
  isWaiting = false,
  results,
  opened,
  children,
}: NotebookPageProps) {
  const { query, find, pick, kind, when, narrow, isAll, showAll, topOf, scrolled, seen } = choices;
  const page = useRef<HTMLElement>(null);
  const rows = list?.rows ?? NO_ROWS;
  const isNarrowed = kind !== "any" || when !== "any";
  const isWhole = isAll || isNarrowed;
  const goesOn = list !== undefined && list.next !== null;
  const days = useMemo(
    () => daysOf(rows, isWhole ? { now, goesOn } : { now, goesOn, most: LATELY }),
    [rows, isWhole, now, goesOn],
  );
  const isSearch = results !== undefined;
  const isFolders = shows === "folders" && !isNarrowed && !isSearch;
  const of = JSON.stringify([
    picked,
    kind,
    when,
    isFolders ? shows : isWhole,
    isSearch && query.trim(),
  ]);
  const { isIn: isInSearch, ...inSearch } = useInSearch();
  const isAside = isSearch || query !== "" || (isFolders ? isNarrowed : isWhole);
  const files = isAside ? undefined : opened?.files;
  const hasOpened = files !== undefined && files.length > 0 && (!isFolders || isInSearch);
  const isOverTree = hasOpened && isFolders;
  const { last, stoodAt } = useOverTree(page, isOverTree);
  const isDrawn = isSearch || (list !== undefined && !isFolders);
  /** What was put at its place: until it is, its rows are missing, and its place says nothing. */
  const placed = useRef<string>(undefined);
  const toTop = useCallback(() => {
    const pane = page.current && scrollPaneIn(page.current);
    placed.current = of;
    if (!stoodAt(topOf(of))) pane?.scrollTo(0, topOf(of));
  }, [topOf, of, stoodAt]);
  useLayoutEffect(() => {
    if (isDrawn) toTop();
  }, [toTop, isDrawn]);
  const change = (
    <SegmentedControl mode="radio" label="Show" items={VIEWS} selected={shows} onSelect={onShow} />
  );
  return (
    <ListPage
      ref={page}
      title="Notebook"
      sections="What is written"
      data-search="wide"
      data-page="notebook"
      data-shows={isFolders ? "folders" : undefined}
      choice={
        <>
          <ProjectSwitch
            title="Show files of"
            projects={projectsOf(known, seen, picked).map((one) => ({
              id: idOf(one),
              name: one === "none" ? NO_PROJECT : one.project,
            }))}
            selected={idOf(picked)}
            onSelect={(id) => pick(pickedBy(id))}
          />
          {size !== "compact" && !isWaiting && change}
          <div className="list-page-choices">
            <Select
              label="Kind"
              choices={KINDS}
              selected={kind}
              onSelect={({ id }) => narrow({ kind: id })}
            />
            <Select
              label="Time"
              choices={WHENS}
              selected={when}
              onSelect={({ id }) => narrow({ when: id })}
            />
          </div>
        </>
      }
      search={
        isWaiting ? "later" : { label: "Search everything written", value: query, onChange: find }
      }
      onKeyDown={(event) => stepRows(event, ROWS)}
      onScrollCapture={({ target, currentTarget }: UIEvent) => {
        const pane = scrollPaneIn(currentTarget);
        if (pane === null || target !== pane || placed.current !== of || isOverTree) return;
        scrolled(of, pane.scrollTop);
      }}
      {...inSearch}
    >
      {size === "compact" && !isWaiting && !isSearch && (
        <div className="notebook-shows">{change}</div>
      )}
      {hasOpened && opened !== undefined && (
        <OpenedLast
          ref={last}
          files={files}
          now={now}
          keepsFocus={isFolders}
          onClear={async () => {
            const isHeld = last.current?.contains(document.activeElement);
            await opened.clear();
            // The button that had focus goes with them.
            const pane = page.current && scrollPaneIn(page.current);
            const box = page.current?.querySelector<HTMLElement>("[type=search]");
            if (isHeld) (isFolders ? box : pane)?.focus({ preventScroll: true });
          }}
        />
      )}
      {isFolders && !isWaiting && (
        <ByFolder
          picked={picked}
          size={size}
          now={now}
          nothing={<Nothing picked={picked} isNarrowed={false} />}
          onRead={toTop}
        />
      )}
      {results ??
        (!isFolders && (
          <>
            {children}
            {list !== undefined && days.length === 0 && (
              <Nothing picked={picked} isNarrowed={isNarrowed} />
            )}
            {rows.some(({ isCut }) => isCut) && (
              <p>The notebook is too large to list whole, so some files may be missing here.</p>
            )}
            {isAll && !isNarrowed && (
              <p>
                <Button variant="link" onPress={() => showAll(false)}>
                  Latest
                </Button>
              </p>
            )}
            <WrittenDays days={days} isLately={!isWhole} isNamed={picked === "all"} />
            {list !== undefined && !isWhole && (rows.length > LATELY || goesOn) && (
              <p>
                <Button variant="link" onPress={() => showAll(true)}>
                  Everything written, by day
                </Button>
              </p>
            )}
            {list !== undefined && isWhole && (
              <ListEnd list={list} rest="the days before" onMore={onMore} />
            )}
          </>
        ))}
    </ListPage>
  );
}

/**
 * Has what was opened last in sight while it stands over the tree, and the tree back at its place
 * once it goes; or with what the person went to in it where that was.
 */
function useOverTree(page: RefObject<HTMLElement | null>, isOverTree: boolean) {
  const last = useRef<HTMLDivElement>(null);
  const height = useRef(0);
  /** Where the tree was before; null while nothing is over it. */
  const stood = useRef<number>(null);
  useLayoutEffect(() => {
    if (isOverTree) height.current = last.current?.offsetHeight ?? 0;
  });
  useLayoutEffect(() => {
    const pane = page.current && scrollPaneIn(page.current);
    if (pane === null) return;
    if (isOverTree) {
      stood.current = pane.scrollTop;
      pane.scrollTo(0, 0);
    } else if (stood.current !== null) {
      const { activeElement: held } = document;
      const isInto = held !== pane && pane.contains(held);
      const isMoved = isInto || pane.scrollTop > 0;
      pane.scrollTo(0, isMoved ? Math.max(0, pane.scrollTop - height.current) : stood.current);
      stood.current = null;
    }
  }, [page, isOverTree]);
  /** Takes `top` for the tree's place, and says whether it is to be put there only later. */
  const stoodAt = useCallback((top: number) => {
    if (stood.current === null) return false;
    stood.current = top;
    return true;
  }, []);
  return { last, stoodAt };
}

function Nothing({ picked, isNarrowed }: { picked: Picked; isNarrowed: boolean }) {
  if (isNarrowed) return <EmptyState title="Nothing written fits that." />;
  return (
    <div className="mark-page">
      <Mark />
      <p className="mark-page-title">{noneIn(picked)}</p>
    </div>
  );
}

/** What is said where there is no file at all. */
function noneIn(picked: Picked): string {
  if (picked === "all") return "Nothing is written in the notebook yet.";
  if (picked === "none") return "Nothing is written outside a project yet.";
  return `Nothing is written in ${picked.project} yet.`;
}
