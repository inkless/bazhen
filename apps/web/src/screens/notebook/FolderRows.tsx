import { Button } from "@bazhen/web-ui/Button.tsx";
import { Icon } from "@bazhen/web-ui/Icon.tsx";
import type { PageTreeRow } from "@bazhen/web-ui/PageTree.tsx";
import type { ReactNode } from "react";
import { RouteLink } from "../../shell/router.tsx";
import { folderOfAction } from "./tree.ts";
import type { LiveTree } from "./use-tree.ts";
import "../tasks/tasks.css";
import "./folder-rows.css";

export type FolderRowsProps = {
  /** The folder, with no folder in it open. */
  tree: LiveTree;
  /** Goes into the folder at a path; without it each has a page of its own. */
  onInto?: ((path: string) => void) | undefined;
  /** The page that is open, by its path in the notebook. */
  place?: string | undefined;
};

/** What is directly in one folder, for a room too narrow for a tree: a folder is gone into. */
export function FolderRows({ tree: { rows, showMore }, onInto, place }: FolderRowsProps) {
  const listed = rows.filter(({ is }) => is !== "note" && is !== "action");
  return (
    <>
      {listed.length > 0 && (
        <ul className="task-rows">
          {listed.map((row) => (
            <li key={row.id}>
              <FolderRow row={row} onInto={onInto} place={place} />
            </li>
          ))}
        </ul>
      )}
      {rows.map(({ is, id, label, aside }) =>
        is === "action" ? (
          <p key={id} className="folder-says">
            <Button variant="link" onPress={() => showMore(folderOfAction(id))}>
              {label}
            </Button>
            {` ${aside}`}
          </p>
        ) : (
          is === "note" && (
            <p key={id} className="folder-says">
              {label}
            </p>
          )
        ),
      )}
    </>
  );
}

type FolderRowProps = {
  row: PageTreeRow;
  onInto: FolderRowsProps["onInto"];
  place: string | undefined;
};

function FolderRow({ row, onInto, place }: FolderRowProps) {
  const { is, id, label, lead, aside } = row;
  const inner = (
    <>
      <Icon name={is === "page" ? "file-text" : "folder"} />
      <span>
        {lead !== undefined && <span className="folder-row-id">{lead}</span>}
        {lead !== undefined && " "}
        {label}
        {aside !== undefined && <small>{aside}</small>}
      </span>
      {is === "folder" && <Icon name="chevron-right" size="sm" />}
    </>
  );
  if (is === "page") {
    return (
      <PageLink path={id} isOpen={id === place}>
        {inner}
      </PageLink>
    );
  }
  if (is !== "folder") {
    return (
      <div className="folder-row" data-off>
        {inner}
      </div>
    );
  }
  const path = id.slice(0, -1);
  if (onInto === undefined) {
    return (
      <RouteLink to={{ name: "notebook-folder", path }} className="folder-row">
        {inner}
      </RouteLink>
    );
  }
  return (
    <button
      type="button"
      className="folder-row"
      aria-current={row.holdsCurrent || undefined}
      onClick={() => onInto(path)}
    >
      {inner}
    </button>
  );
}

type PageLinkProps = { path: string; isOpen: boolean; children: ReactNode };

const PageLink = ({ path, isOpen, children }: PageLinkProps) => (
  <RouteLink to={{ name: "notebook-file", path }} className="folder-row" isWithin={isOpen}>
    {children}
  </RouteLink>
);
