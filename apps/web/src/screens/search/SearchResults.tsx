import { Button } from "@bazhen/web-ui/Button.tsx";
import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { LiveStatus } from "@bazhen/web-ui/LiveStatus.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import {
  countOf,
  type Fewer,
  type HeldSearch,
  isLike,
  keyOf,
  type Search,
  type Searching,
  type SearchResult,
  type Sought,
  textCountOf,
  wordsOf,
} from "../../subjects/search.ts";
import { ListSection } from "../list/ListPage.tsx";
import { NameRows } from "./NameRow.tsx";
import { ResultRow } from "./ResultRow.tsx";
import "../tasks/tasks.css";
import "./search.css";

export type SearchResultsProps = {
  searching: Searching;
  /** What has one word fewer; null until it is known, and where something was found. */
  fewer: readonly Fewer[] | null;
  /** How many there are of any state, kind and time; null where none were left out, or until it is known. */
  wider?: number | null;
  /** The clock the results' ages are counted to. */
  now: number;
  /** Seeks `find` in place of what is typed, or the same in every project, or of any state, kind and time. */
  onSeek: (next: { find?: string; isEverywhere?: boolean; isOfAny?: boolean }) => void;
};

/** How many names stand over what was found in the text, and how many where the first stands for others. */
const FIRST = 3;
const FIRST_OF_MANY = 4;

/** How many results are shown of what has one word fewer. */
const FEW = 5;

/** How long a search may take before the page says that it still searches. */
const SLOW_MS = 500;

/** Whether `isOn` has been so for `ms`. */
function useLate(isOn: boolean, ms: number): boolean {
  const [isLate, setLate] = useState(false);
  useEffect(() => {
    if (!isOn) return undefined;
    const due = setTimeout(() => setLate(true), ms);
    return () => {
      clearTimeout(due);
      setLate(false);
    };
  }, [isOn, ms]);
  return isOn && isLate;
}

/** What a search found, the best places first; and where it found nothing, what comes near. */
export function SearchResults({ searching, fewer, wider = null, now, onSeek }: SearchResultsProps) {
  const { held, failure, isSearching, again } = searching;
  const isSlow = useLate(isSearching, SLOW_MS);
  if (held === null) {
    if (failure === null) return <Skeleton label="Searching" />;
    return <ErrorState message={`Couldn't search: ${failure}`} onRetry={again} />;
  }
  const { found, sought } = held;
  const said = isSlow ? "Searching…" : summaryOf(found, sought);
  const elsewhere = found.elsewhere.reduce((sum, { count }) => sum + count, 0);
  const isNone = countOf(found) === 0;
  const like = found.names[0]?.like ?? null;
  return (
    <div className="search-results">
      {failure !== null && <ErrorState message={`Couldn't search: ${failure}`} onRetry={again} />}
      <LiveStatus text={isSearching && !isSlow ? "" : said} />
      <p>
        {said}
        {like !== null && !isSlow && (
          <>
            {" "}
            <Button variant="link" onPress={() => onSeek({ find: like })}>
              {`Search for “${like}”`}
            </Button>
          </>
        )}
        {elsewhere > 0 && !isSlow && (
          <>
            {" "}
            <Button variant="link" onPress={() => onSeek({ isEverywhere: true })}>
              {`${elsewhere.toLocaleString("en")}${isNone && like === null ? "" : " more"} in other projects`}
            </Button>
          </>
        )}
        {isNone && wider !== null && wider > 0 && !isSlow && (
          <>
            {" "}
            <Button variant="link" onPress={() => onSeek({ isOfAny: true })}>
              {`${wider.toLocaleString("en")} of any ${sought.of === "tasks" ? "state" : "kind"} and time`}
            </Button>
          </>
        )}
      </p>
      {!isSlow && <LeftOut found={found} again={again} />}
      {isNone &&
        fewer?.map((one) => (
          <WithFewer key={one.word} fewer={one} sought={sought} now={now} onSeek={onSeek} />
        ))}
      <Names key={sought.find} searching={searching} held={held} now={now} />
      <InTheText searching={searching} held={held} now={now} />
    </div>
  );
}

/** How many were found, or that nothing was, and where. */
export function summaryOf(found: Search, sought: Sought): string {
  const { find, project, of, state, kind, since, before } = sought;
  const isOfTasks = of === "tasks";
  const isCut = found.outOfTime;
  if (countOf(found) > 0) return `${countsOf(found, sought)}${isCut ? " so far" : ""}.`;
  const words = `“${find.trim()}”`;
  if (isCut) return "The search ran out of time before it found anything.";
  const isTimed = since !== undefined || before !== undefined;
  const nothing = [
    isOfTasks ? "No task" : "Nothing",
    state !== undefined && "in that state",
    kind !== undefined && "of that kind",
    isTimed && "from that time",
  ]
    .filter(Boolean)
    .join(" ");
  // Nothing can be said of the files that weren't listed.
  const none = `Nothing was found for ${words} in what was listed.`;
  if (isLike(found)) {
    const names = found.nameCount === 1 ? "This name is" : "These names are";
    return `${found.more ? none : `${nothing} has ${words}.`} ${names} like it.`;
  }
  if (found.more) return none;
  if (project === undefined) return `${nothing} in any project has ${words}.`;
  if (found.elsewhere.length > 0) {
    return `${nothing} ${project === null ? "outside a project" : `in ${project}`} has ${words}.`;
  }
  return `${nothing} has ${words}, ${project === null ? "in a project or outside one" : `in ${project} or any other project`}.`;
}

const countOfNames = (count: number) =>
  count === 1 ? "1 name" : `${count.toLocaleString("en")} names`;

/** How many are called so, and how many say so. */
function countsOf(found: Search, { of, find }: Sought): string {
  const texts = textCountOf(found);
  const one = of === "tasks" ? "task" : "task or folder";
  const many = of === "tasks" ? "tasks" : "tasks and folders";
  const inText = `${texts.toLocaleString("en")} ${texts === 1 ? one : many}`;
  const it = wordsOf(find).length > 1 ? "them" : "it";
  if (found.nameCount === 0) return `${inText} ${texts === 1 ? "has" : "have"} ${it} in the text`;
  const names = countOfNames(found.nameCount);
  return texts === 0 ? names : `${names}, and ${inText} whose text has ${it}`;
}

/** What the search didn't look in, and why. */
function LeftOut({ found, again }: { found: Search; again: () => void }) {
  const { leftOut, more, outOfTime } = found;
  const files = leftOut === 1 ? "1 file" : `${leftOut.toLocaleString("en")} files`;
  if (outOfTime) {
    return (
      <p>
        {leftOut > 0
          ? `It stopped after 3 seconds, with ${files} not looked in. `
          : "It stopped after 3 seconds, before it knew every file. "}
        <Button variant="link" onPress={again}>
          Search again to get further
        </Button>
      </p>
    );
  }
  return (
    <>
      {leftOut > 0 && (
        <p>{`${files} couldn't be looked in: too large, or Bazhen isn't allowed to read ${leftOut === 1 ? "it" : "them"}.`}</p>
      )}
      {more && <p>The notebook is too large to list whole, so some files were left out.</p>}
    </>
  );
}

const NONE_CALLED: HeldSearch["called"] = new Map();

type WithFewerProps = Pick<SearchResultsProps, "now" | "onSeek"> & {
  fewer: Fewer;
  sought: Sought;
};

function WithFewer({ fewer: { word, sought, found }, sought: own, now, onSeek }: WithFewerProps) {
  const id = useId();
  const count = countOf(found);
  const names = isLike(found) ? [] : found.names.slice(0, FEW);
  const results = found.results.slice(0, FEW - names.length);
  const isWider = sought.project !== own.project;
  const seek = () => onSeek({ find: sought.find, isEverywhere: isWider });
  return (
    <ListSection id={id} title={`Without “${word}”`} aside={<Count of={count} />}>
      {names.length > 0 && (
        <NameRows
          names={names.map((name) => ({ ...name, alike: 0 }))}
          called={NONE_CALLED}
          find={sought.find}
          now={now}
          isNamed={sought.project === undefined}
        />
      )}
      {results.length > 0 && <Rows results={results} {...{ sought, now }} />}
      {count > names.length + results.length && (
        <p>
          <Button variant="link" onPress={seek}>
            {`All ${count.toLocaleString("en")} for “${sought.find}”`}
          </Button>
        </p>
      )}
    </ListSection>
  );
}

type SectionsProps = { searching: Searching; held: HeldSearch; now: number };

/**
 * The list of names, and what is to be called as more are asked for: the button that asks goes or
 * moves with that, so the first row that comes has the focus in its place.
 */
function useFirstNew() {
  const list = useRef<HTMLUListElement>(null);
  const before = useRef<ReadonlySet<Element> | null>(null);
  useLayoutEffect(() => {
    const isNew = (row: Element) => before.current?.has(row) === false;
    const first = [...(list.current?.children ?? [])].find(isNew);
    if (first === undefined) return;
    before.current = null;
    const { activeElement } = document;
    const isElsewhere =
      activeElement !== document.body &&
      list.current?.parentElement?.contains(activeElement) !== true;
    if (!isElsewhere) first.querySelector("a")?.focus();
  });
  const asked = () => {
    before.current = new Set(list.current?.children);
  };
  return { list, asked };
}

/** What is called so: the first few, until the person asks for all. */
function Names({ searching: { moreNames, moreCalled }, held, now }: SectionsProps) {
  const id = useId();
  const { list, asked } = useFirstNew();
  const { found, sought, isAllNames, called } = held;
  const { names, nameCount, namesNext } = found;
  if (names.length === 0) return null;
  const first = (names[0]?.alike ?? 0) > 0 ? FIRST_OF_MANY : FIRST;
  // A link for one more would take the line that one takes.
  const isEach = isAllNames || (namesNext === null && names.length <= first + 1);
  const title = isLike(found) ? `Names like “${sought.find.trim()}”` : "Names";
  return (
    <ListSection id={id} title={title} aside={<Count of={nameCount} />}>
      <NameRows
        list={list}
        names={isEach ? names : names.slice(0, first)}
        called={called}
        onMoreCalled={
          moreCalled &&
          ((name) => {
            asked();
            moreCalled(name);
          })
        }
        find={sought.find}
        now={now}
        isNamed={sought.project === undefined}
      />
      {(namesNext !== null || !isEach) && (
        <p>
          <Button
            variant="link"
            isDisabled={moreNames === undefined}
            onPress={() => {
              asked();
              moreNames?.();
            }}
          >
            {names.length === nameCount ? `All ${countOfNames(nameCount)}` : "More names"}
          </Button>
        </p>
      )}
    </ListSection>
  );
}

/** What says so, in a heading, in a line, or on one page with the words apart. */
function InTheText({ searching: { readMore }, held: { found, sought }, now }: SectionsProps) {
  const id = useId();
  if (found.results.length === 0) return null;
  return (
    <ListSection id={id} title="In the text" aside={<Count of={textCountOf(found)} />}>
      <Rows results={found.results} sought={sought} now={now} />
      {found.next !== null && (
        <p>
          <Button isDisabled={readMore === undefined} onPress={() => readMore?.()}>
            Show more
          </Button>
        </p>
      )}
    </ListSection>
  );
}

const Count = ({ of }: { of: number }) => (
  <span className="list-section-count" data-tone="neutral">
    {of.toLocaleString("en")}
  </span>
);

type RowsProps = { results: readonly SearchResult[]; sought: Sought; now: number };

const Rows = ({ results, sought, now }: RowsProps) => (
  <ul className="task-rows" data-numbered>
    {results.map((result) => (
      <li key={keyOf(result)}>
        <ResultRow
          result={result}
          find={sought.find}
          now={now}
          isNamed={sought.project === undefined}
        />
      </li>
    ))}
  </ul>
);
