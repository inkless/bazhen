import { Button } from "@bazhen/web-ui/Button.tsx";
import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { LiveStatus } from "@bazhen/web-ui/LiveStatus.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { useEffect, useId, useState } from "react";
import {
  countOf,
  type Fewer,
  type HeldSearch,
  keyOf,
  type Search,
  type Searching,
  type SearchPart,
  type SearchResult,
  type Sought,
} from "../../subjects/search.ts";
import { ListSection } from "../list/ListPage.tsx";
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

type Section = {
  readonly title: string;
  readonly parts: readonly SearchPart[];
  /** Folds it where one of these parts has a result, under what unfolds it. */
  readonly fold?: { readonly under: readonly SearchPart[]; readonly label: (n: number) => string };
};

const BEST: readonly SearchPart[] = ["number", "name", "heading", "text"];

const SECTIONS: readonly Section[] = [
  { title: "In the name", parts: ["number", "name"] },
  { title: "In a heading", parts: ["heading"] },
  { title: "In the text", parts: ["text"] },
  {
    title: "The words apart, on one page",
    parts: ["apart"],
    fold: { under: BEST, label: (n) => `Show ${n} with the words in different places` },
  },
  {
    title: "Only in a file's name",
    parts: ["fileName"],
    fold: { under: [...BEST, "apart"], label: (n) => `Show ${n} found only by a file's name` },
  },
];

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
  return (
    <div className="search-results">
      {failure !== null && <ErrorState message={`Couldn't search: ${failure}`} onRetry={again} />}
      <LiveStatus text={isSearching && !isSlow ? "" : said} />
      <p>
        {said}
        {elsewhere > 0 && !isSlow && (
          <>
            {" "}
            <Button variant="link" onPress={() => onSeek({ isEverywhere: true })}>
              {`${elsewhere.toLocaleString("en")}${isNone ? "" : " more"} in other projects`}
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
      <Sections searching={searching} held={held} now={now} />
    </div>
  );
}

/** How many were found, or that nothing was, and where. */
export function summaryOf(found: Search, sought: Sought): string {
  const { find, project, of, state, kind, since, before } = sought;
  const isOfTasks = of === "tasks";
  const count = countOf(found);
  const isCut = found.outOfTime;
  if (count > 0) {
    const one = isOfTasks ? "task" : "result";
    const results = count === 1 ? `1 ${one}` : `${count.toLocaleString("en")} ${one}s`;
    return `${results}${isCut ? " so far" : ""}${count === 1 ? "" : ", the best first"}.`;
  }
  const words = `“${find.trim()}”`;
  if (found.counts.fileName > 0) {
    return isCut
      ? `Only files' names have ${words} so far.`
      : `Only files' names have ${words}, and nothing that is written.`;
  }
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
  if (project === undefined) return `${nothing} in any project has ${words}.`;
  if (found.elsewhere.length > 0) {
    return `${nothing} ${project === null ? "outside a project" : `in ${project}`} has ${words}.`;
  }
  return `${nothing} has ${words}, ${project === null ? "in a project or outside one" : `in ${project} or any other project`}.`;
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

type WithFewerProps = Pick<SearchResultsProps, "now" | "onSeek"> & {
  fewer: Fewer;
  sought: Sought;
};

function WithFewer({ fewer: { word, sought, found }, sought: own, now, onSeek }: WithFewerProps) {
  const id = useId();
  const count = countOf(found);
  const isWider = sought.project !== own.project;
  const seek = () => onSeek({ find: sought.find, isEverywhere: isWider });
  return (
    <ListSection id={id} title={`Without “${word}”`} aside={<Count of={count} />}>
      <Rows
        results={found.results.filter(({ part }) => part !== "fileName").slice(0, FEW)}
        {...{ sought, now }}
      />
      {count > FEW && (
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

function Sections({ searching: { readMore, unfold }, held, now }: SectionsProps) {
  const id = useId();
  const { found, sought, unfolded } = held;
  const drawn = SECTIONS.flatMap((section) => {
    const { parts, fold } = section;
    const results = found.results.filter(({ part }) => parts.includes(part));
    if (results.length === 0) return [];
    const isFolded =
      fold !== undefined &&
      !parts.some((part) => unfolded.includes(part)) &&
      fold.under.some((part) => found.counts[part] > 0);
    const count = parts.reduce((sum, part) => sum + found.counts[part], 0);
    return [{ ...section, results, count, isFolded }];
  });
  return (
    <>
      {drawn.map(({ title, parts, results, count, isFolded, fold }) => (
        <ListSection key={title} id={`${id}${parts[0]}`} title={title} aside={<Count of={count} />}>
          {isFolded ? (
            <p>
              <Button variant="link" onPress={() => parts.forEach(unfold)}>
                {fold?.label(count)}
              </Button>
            </p>
          ) : (
            <Rows results={results} sought={sought} now={now} />
          )}
        </ListSection>
      ))}
      {found.next !== null && drawn.at(-1)?.isFolded === false && (
        <p>
          <Button isDisabled={readMore === undefined} onPress={() => readMore?.()}>
            Show more
          </Button>
        </p>
      )}
    </>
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
