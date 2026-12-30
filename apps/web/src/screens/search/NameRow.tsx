import { Button } from "@bazhen/web-ui/Button.tsx";
import { Icon } from "@bazhen/web-ui/Icon.tsx";
import type { Ref } from "react";
import { RouteLink } from "../../shell/router.tsx";
import { type Route, taskRoute } from "../../shell/routes.ts";
import { type Called, nameKeyOf, type SearchName } from "../../subjects/search.ts";
import { since } from "../fleet/line.ts";
import { isPicture, kindOf } from "../task-files/files.ts";
import { fileRoute } from "../task-files/folder.ts";
import { isPlaced, markedName } from "./marks.ts";
import { Marks, standsOf } from "./ResultRow.tsx";

export type NameRowProps = {
  name: SearchName;
  /** The words it was found by. */
  find: string;
  now: number;
  /** A task's project is said, as others stand beside it. A folder's and a file's always is. */
  isNamed: boolean;
};

/** A task, a folder or a file that is called so: its name leads to it, and under it is where it is. */
export function NameRow({ name, find, now, isNamed }: NameRowProps) {
  const { of, task, at, like } = name;
  const id =
    of === "task" ? task?.shortId : <Icon name={of === "folder" ? "folder" : "file-text"} />;
  const [kind, place, facts] = saidOf(name, isNamed);
  const sought = like ?? find;
  return (
    <div className="search-result search-name">
      <div className="task-row">
        {id && <span className="task-row-id">{id}</span>}
        <RouteLink to={routeOf(name)} className="task-row-title">
          <Marks of={markedName(name.name, sought)} />
        </RouteLink>
        {at !== null && <span className="task-row-age">{since(at, now)}</span>}
      </div>
      <p className="search-place">
        <span className="search-where">
          {kind}
          {place && " · "}
          <Marks of={markedName(place, isPlaced(name.name, sought) ? sought : "")} />
          {facts && ` · ${facts}`}
        </span>
      </p>
    </div>
  );
}

export type NameRowsProps = Omit<NameRowProps, "name"> & {
  names: readonly SearchName[];
  list?: Ref<HTMLUListElement>;
  /** Those opened under a row that stands for them, by its name. */
  called: ReadonlyMap<string, Called>;
  /** Opens or reads more of those of one name; undefined while something is read. */
  onMoreCalled?: ((name: string) => void) | undefined;
};

/** Names, each a row; one that stands for others of its name has those under it once they are opened. */
export const NameRows = ({ names, list, called, onMoreCalled, ...row }: NameRowsProps) => (
  <ul ref={list} className="task-rows" data-numbered>
    {names.flatMap((name) => {
      const key = nameKeyOf(name);
      const opened = called.get(name.name);
      const others = opened?.names.filter((other) => nameKeyOf(other) !== key) ?? [];
      const left = name.alike - others.length;
      const isMore = name.alike > 0 && left > 0 && opened?.next !== null;
      const under = [name, ...others];
      return under.map((one, i) => (
        <li key={`${key} ${nameKeyOf(one)}`}>
          <NameRow name={one} {...row} />
          {isMore && i === under.length - 1 && (
            <p className="search-place search-more">
              <Button
                variant="link"
                isDisabled={onMoreCalled === undefined}
                onPress={() => onMoreCalled?.(name.name)}
              >
                {`${left.toLocaleString("en")} more ${left === 1 ? "is" : "are"} called ${name.name}`}
              </Button>
            </p>
          )}
        </li>
      ));
    })}
  </ul>
);

function routeOf({ of, task, file, path }: SearchName): Route {
  if (of === "task" && task !== null) return taskRoute(task.id, task.shortId);
  return file === null ? { name: "notebook-folder", path } : fileRoute(file);
}

/** What kind of file `path` is, in a word or two. */
function kindWords(path: string): string {
  const { shown, tag } = kindOf(path);
  if (shown === "markdown") return "Notes";
  if (shown === "html") return "Web page";
  if (isPicture(path)) return "Picture";
  return tag === "TXT" ? "Text" : tag === "LOG" ? "Log" : "File";
}

/** What it is, where, and what else there is to say of it. */
function saidOf(name: SearchName, isNamed: boolean): readonly [string, string, string] {
  const { of, task, file, below, fileCount } = name;
  const project = name.project ?? "No project";
  if (of === "task") return ["Task", isNamed ? project : "", (task && standsOf(task.stands)) ?? ""];
  const folders = below === "" ? [] : below.split("/");
  const place = [project, task && (task.shortId ?? task.title), ...folders].filter(Boolean);
  const files = fileCount === 1 ? "1 file" : `${fileCount.toLocaleString("en")} files`;
  const facts = [
    task?.shortId && task.title,
    file === null && files,
    file?.kept && "an old version",
  ];
  const kind = file === null ? "Folder" : kindWords(file.path);
  return [kind, place.join(" › "), facts.filter(Boolean).join(" · ")];
}
