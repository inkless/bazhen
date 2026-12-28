import { Button } from "@bazhen/web-ui/Button.tsx";
import { EmptyState } from "@bazhen/web-ui/EmptyState.tsx";
import { SegmentedControl } from "@bazhen/web-ui/SegmentedControl.tsx";
import { type ReactNode, type UIEvent, useCallback, useLayoutEffect, useMemo, useRef } from "react";
import { Mark } from "../../shell/Mark.tsx";
import { scrollPaneIn } from "../../shell/ScrollPane.tsx";
import type { SizeClass } from "../../shell/Shell.tsx";
import type { Shows } from "../../subjects/notebook-view.ts";
import type { Paged } from "../../subjects/paged.ts";
import type { Written } from "../../subjects/written.ts";
import { Choice } from "../list/Choice.tsx";
import { ListEnd } from "../list/ListEnd.tsx";
import { ListPage } from "../list/ListPage.tsx";
import { ProjectSwitch } from "../list/ProjectSwitch.tsx";
import { WHENS } from "../list/when.ts";
import { stepRows } from "../row-keys.ts";
import type { NotebookChoices } from "./choices.tsx";
import { daysOf } from "./days.ts";
import { ByFolder } from "./ByFolder.tsx";
import { idOf, type Picked, pickedBy, projectsOf } from "./folders.ts";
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
  const isDrawn = isSearch || (list !== undefined && !isFolders);
  /** What was put at its place: until it is, its rows are missing, and its place says nothing. */
  const placed = useRef<string>(undefined);
  const toTop = useCallback(() => {
    const pane = page.current && scrollPaneIn(page.current);
    placed.current = of;
    pane?.scrollTo(0, topOf(of));
  }, [topOf, of]);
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
            <Choice
              label="Kind"
              options={KINDS}
              selected={kind}
              onSelect={(to) => narrow({ kind: to })}
            />
            <Choice
              label="Time"
              options={WHENS}
              selected={when}
              onSelect={(to) => narrow({ when: to })}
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
        if (pane !== null && target === pane && placed.current === of) scrolled(of, pane.scrollTop);
      }}
    >
      {size === "compact" && !isWaiting && !isSearch && (
        <div className="notebook-shows">{change}</div>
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
