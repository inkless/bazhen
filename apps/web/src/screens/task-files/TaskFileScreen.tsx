import { useEffect } from "react";
import { PageLink, PageMessage } from "../../shell/PageMessage.tsx";
import { navigate } from "../../shell/router.tsx";
import { useFolderFiles } from "../../subjects/task-files.ts";
import { isMissing } from "../agent/agent.ts";
import { NoSuchTask } from "../tasks/NoSuchTask.tsx";
import { FileOf, type MissingFile } from "./FileOf.tsx";
import { fileRoute, ownerRoute } from "./folder.ts";

/**
 * Where the file at `path` of task `id`'s folder had its page: it leads on to the one it has in the
 * notebook, with no step back to here.
 */
export function TaskFileScreen({ id, path }: { id: string; path: string }) {
  const folder = { of: "task", id } as const;
  const files = useFolderFiles(folder);
  if (files.status === "failed" && isMissing(files.code ?? null)) return <NoSuchTask />;
  return (
    <FileOf folder={folder} files={files} path={path} Missing={NoFile}>
      {({ file }) => <LedOn address={file.address} />}
    </FileOf>
  );
}

function LedOn({ address }: { address: string }) {
  useEffect(() => navigate(fileRoute({ address }), { replace: true }), [address]);
  return null;
}

const NoFile = ({ title, folder }: MissingFile) => (
  <PageMessage title={title}>
    <PageLink to={ownerRoute(folder)}>Go to the task</PageLink>
  </PageMessage>
);
