import { RouteLink } from "../../shell/router.tsx";
import { type Route, taskRoute } from "../../shell/routes.ts";
import type { SearchHit, SearchResult } from "../../subjects/search.ts";
import { since } from "../fleet/line.ts";
import { fileRoute } from "../task-files/folder.ts";
import { chipOf } from "../tasks/stands.tsx";
import { marked } from "./marks.ts";

export type ResultRowProps = {
  result: SearchResult;
  /** The words it was found by. */
  find: string;
  now: number;
  /** Its project is said, as others stand beside it. */
  isNamed: boolean;
};

/** A task or a folder that was found: its name leads to it, and the line under it to the file that has the words. */
export function ResultRow({ result, find, now, isNamed }: ResultRowProps) {
  const { task, at, hit, files } = result;
  const newest = hit?.file ?? files[0];
  const page = task === null ? newest && fileRoute(newest) : taskRoute(task.id, task.shortId);
  const facts = factsOf(result, isNamed);
  const title = <Marked text={task?.title ?? folderName(result)} find={find} />;
  return (
    <div className="search-result">
      <div className="task-row">
        {task?.shortId && <span className="task-row-id">{task.shortId}</span>}
        {page === undefined ? (
          <span className="task-row-title">{title}</span>
        ) : (
          <RouteLink to={page} className="task-row-title">
            {title}
          </RouteLink>
        )}
        {at !== null && <span className="task-row-age">{since(at, now)}</span>}
      </div>
      {hit === null ? (
        facts !== "" && (
          <p className="search-place">
            <span className="search-where">{facts}</span>
          </p>
        )
      ) : (
        <Place hit={hit} facts={facts} find={find} brief={page} />
      )}
    </div>
  );
}

type PlaceProps = { hit: SearchHit; facts: string; find: string; brief: Route | undefined };

/** Where the words are: their line, and in which file, under which heading. */
function Place({ hit: { file, line, under }, facts, find, brief }: PlaceProps) {
  // One found by its name or its place is known by it, and by what it calls itself only then.
  const isNamed = file !== null && line === null;
  const name = file === null ? "What the task is" : isNamed ? file.path : (file.says ?? file.path);
  const where = (under === null || under === name ? [name] : [name, under]).join(" › ");
  const to = file === null ? brief : fileRoute(file);
  const words = (
    <>
      {line !== null && (
        <span className="search-line">
          <Marked text={line} find={find} />
        </span>
      )}
      <span className="search-where">
        {isNamed ? <Marked text={where} find={find} /> : where}
        {isNamed && file.says !== null && ` · ${file.says}`}
        {facts && ` · ${facts}`}
      </span>
    </>
  );
  if (to === undefined) return <p className="search-place">{words}</p>;
  return (
    <RouteLink to={to} className="search-place">
      {words}
    </RouteLink>
  );
}

const Marked = ({ text, find }: { text: string; find: string }) =>
  marked(text, find).map((part, i) =>
    part.isFound ? <mark key={i}>{part.text}</mark> : <span key={i}>{part.text}</span>,
  );

/** What a folder of no task is called. */
export const folderName = ({ below, project }: SearchResult) =>
  below || (project === null ? "Notebook" : `${project}, its own files`);

function factsOf(
  { task, project, hit, places, pages, named }: SearchResult,
  isNamed: boolean,
): string {
  const stands = task && standsOf(task.stands);
  const more = named === 2 ? "1 more file fits" : `${named - 1} more files fit`;
  const many = pages > 1 ? `${places} places on ${pages} pages` : `${places} places`;
  return [
    isNamed && (project ?? "No project"),
    stands,
    hit?.file?.kept && "an old version",
    places > 1 && many,
    named > 1 && more,
  ]
    .filter(Boolean)
    .join(" · ");
}

function standsOf(stands: NonNullable<SearchResult["task"]>["stands"]): string | undefined {
  const chip =
    stands === "done" || stands === "cancelled"
      ? chipOf({ state: stands, stands: null })
      : chipOf({ state: "open", stands });
  return chip?.label.toLowerCase();
}
