import { EmptyState } from "@bazhen/web-ui/EmptyState.tsx";
import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { RouteLink } from "../../shell/router.tsx";
import { useTask } from "../../subjects/task.ts";
import { taskName } from "../../subjects/tasks.ts";
import {
  type FolderFile,
  type FolderFiles,
  useTaskFile,
  useTaskFiles,
} from "../../subjects/task-files.ts";
import { isMissing } from "../agent/agent.ts";
import { useClock } from "../live.ts";
import { NoSuchTask } from "../tasks/NoSuchTask.tsx";
import { useShortAddress } from "../tasks/short-address.ts";
import { Reader } from "./Reader.tsx";

/** How often the page's ages move on. */
const TICK_MS = 30_000;

/**
 * The file at `path` of task `id`'s folder. Only one the task's own list names is opened, at the
 * address the list gives it, so an address of the app never picks what is read. `id` is the task's
 * short id, or its long one, which the address then gives way to the short one for. `now` pins the
 * clock its age is counted to.
 */
export function ReaderScreen({ id, path, now }: { id: string; path: string; now?: number }) {
  const live = useTask(id);
  const files = useTaskFiles(id);
  const clock = useClock(TICK_MS, now);
  useShortAddress(id, live, path);
  if (live.status === "error" && isMissing(live.error.code)) return <NoSuchTask />;
  if (files.status === "reading") return <Skeleton label="Loading the file" />;
  const list = files.data;
  const problem =
    files.status === "failed" ? `Can't list the task's files: ${files.message}` : null;
  if (list === undefined) return <ErrorState message={problem ?? ""} />;
  const file = list.files.find((one) => one.path === path);
  if (file === undefined) {
    return (
      <EmptyState
        title={
          list.more
            ? "The file isn't among those listed, and there may be more than these."
            : "There's no such file in the task's folder."
        }
      >
        <RouteLink to={{ name: "task", id }}>Go to the task</RouteLink>
      </EmptyState>
    );
  }
  const card = live.status === "loading" ? null : (live.data?.card ?? null);
  const name = card === null ? "" : taskName(card);
  return <OpenFile task={{ id, name }} list={list} file={file} now={clock} problem={problem} />;
}

type OpenFileProps = {
  task: { readonly id: string; readonly name: string };
  list: FolderFiles;
  file: FolderFile;
  now: number;
  problem: string | null;
};

const OpenFile = (props: OpenFileProps) => <Reader {...props} read={useTaskFile(props.file)} />;
