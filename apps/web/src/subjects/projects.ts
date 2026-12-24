import { ProjectCommandResponse, ProjectRow, type ViewBody } from "@bazhen/protocol/web";
import { useCallback, useMemo } from "react";
import type { Async } from "../store/async.ts";
import { useStores, useView } from "../store/hooks.ts";
import { viewRef } from "../store/views.ts";
import { rowReader } from "./rows.ts";

export type SavedProject = Pick<ProjectRow, "id" | "name" | "folder" | "groupId">;

const VIEW = "work.projects";
const reader = rowReader(VIEW, ProjectRow);
const REF = viewRef(VIEW, {});

/** The projects the person saved, by name, whether or not they have agents. */
export function useSavedProjects(): Async<readonly SavedProject[]> {
  const read = reader(useStores());
  const select = useCallback(
    (body: ViewBody) => (body.lists.projects ?? []).flatMap((raw) => read(raw) ?? []),
    [read],
  );
  return useView(REF, select);
}

/** Saving a project. It posts once under the key given, and rejects with a ProblemError. */
export interface ProjectActions {
  save(project: Pick<SavedProject, "name" | "folder">, key: string): Promise<SavedProject>;
}

export function useProjectActions(): ProjectActions {
  const { client } = useStores();
  return useMemo(
    () => ({
      save: async (project, key) => {
        const made = await client.act("/v1/projects", project, key, ProjectCommandResponse);
        return { id: made.projectId, name: made.name, folder: made.folder };
      },
    }),
    [client],
  );
}
