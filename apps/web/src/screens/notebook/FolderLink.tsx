import type { PropsWithChildren } from "react";
import { LinksTaken, RouteLink } from "../../shell/router.tsx";
import { type FolderFile, placeOf } from "../../subjects/task-files.ts";
import { fileRoute } from "../task-files/folder.ts";
import { useNotebookChoices } from "./choices.tsx";

type FolderLinkProps = PropsWithChildren<{
  /** The file of the folder it opens at. */
  first: Pick<FolderFile, "address">;
  className: string;
  label?: string;
}>;

/**
 * Leads to all files of a folder, in the notebook, which has no page of the folder alone: to one file
 * with the list beside it, or open over it in a room too narrow for that.
 */
export function FolderLink({ first, children, ...link }: FolderLinkProps) {
  const { list } = useNotebookChoices();
  const ask = () => {
    list(placeOf(first));
    return false;
  };
  return (
    <LinksTaken value={ask}>
      <RouteLink to={fileRoute(first)} {...link}>
        {children}
      </RouteLink>
    </LinksTaken>
  );
}
