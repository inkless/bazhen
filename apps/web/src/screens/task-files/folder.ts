import type { Route } from "../../shell/routes.ts";
import { type Folder, type FolderFile, placeOf } from "../../subjects/task-files.ts";

/** The page of a file of the notebook. */
export const fileRoute = (file: Pick<FolderFile, "address">): Route => ({
  name: "notebook-file",
  path: placeOf(file),
});

/** The page of the task or the agent whose folder it is. */
export const ownerRoute = ({ of, id }: Folder): Route =>
  of === "task" ? { name: "task", id } : { name: "agent", id };

/** The path in the notebook of the folder that `file` is listed in. */
export const topOf = (file: FolderFile) => placeOf(file).slice(0, -(file.path.length + 1));
