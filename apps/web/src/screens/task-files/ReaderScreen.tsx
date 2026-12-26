import { PageLink, PageMessage } from "../../shell/PageMessage.tsx";
import { useTask } from "../../subjects/task.ts";
import { taskName } from "../../subjects/tasks.ts";
import { useFolderFiles } from "../../subjects/task-files.ts";
import { isMissing } from "../agent/agent.ts";
import { useClock } from "../live.ts";
import { NoSuchTask } from "../tasks/NoSuchTask.tsx";
import { useShortAddress } from "../tasks/short-address.ts";
import { FileOf, type MissingFile } from "./FileOf.tsx";
import { ownerRoute } from "./folder.ts";

/** How often the page's ages move on. */
const TICK_MS = 30_000;

/**
 * The file at `path` of task `id`'s folder. `id` is the task's short id, or its long one, which the
 * address then gives way to the short one for. `now` pins the clock its age is counted to.
 */
export function ReaderScreen({ id, path, now }: { id: string; path: string; now?: number }) {
  const live = useTask(id);
  const folder = { of: "task", id } as const;
  const files = useFolderFiles(folder);
  const clock = useClock(TICK_MS, now);
  useShortAddress(id, live, { path });
  if (live.status === "error" && isMissing(live.error.code)) return <NoSuchTask />;
  const card = live.status === "loading" ? null : (live.data?.card ?? null);
  const name = card === null ? "" : taskName(card);
  return (
    <FileOf folder={folder} name={name} files={files} path={path} now={clock} Missing={NoFile} />
  );
}

const NoFile = ({ title, folder }: MissingFile) => (
  <PageMessage title={title}>
    <PageLink to={ownerRoute(folder)}>{`Go to the ${folder.of}`}</PageLink>
  </PageMessage>
);
