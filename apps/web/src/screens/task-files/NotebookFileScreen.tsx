import { Button } from "@bazhen/web-ui/Button.tsx";
import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { useEffect, useState } from "react";
import { useHost } from "../../host/hooks.ts";
import { PageLink, PageMessage } from "../../shell/PageMessage.tsx";
import { LinksTaken, RouteLink, navigate, useCameFrom } from "../../shell/router.tsx";
import { type Route, taskRoute } from "../../shell/routes.ts";
import type { SizeClass } from "../../shell/Shell.tsx";
import { useToast } from "../../shell/toasts.tsx";
import { WayBack } from "../../shell/WayBack.tsx";
import {
  type NotebookFile,
  type NotebookFolder,
  placeOf,
  useNotebookFile,
} from "../../subjects/task-files.ts";
import { isMissing } from "../agent/agent.ts";
import { useClock } from "../live.ts";
import { Beside, BesideOnPhone, ownOf, useStanding } from "../notebook/Beside.tsx";
import { useNotebookChoices } from "../notebook/choices.tsx";
import { useNameOf } from "../page-name.ts";
import { NOT_LISTED, OpenFile } from "./FileOf.tsx";
import "../tasks/task-page.css";

/** How often the page's ages move on. */
const TICK_MS = 30_000;

export type NotebookFileScreenProps = {
  path: string;
  size: SizeClass;
  /** Pins the clock its age is counted to. */
  now?: number;
};

/**
 * The file at `path` of the notebook, with the files of its folder beside it. An address it had before
 * its task was in a project gives way to the one it has now. While the next file is read, the files
 * beside the one before it stay.
 */
export function NotebookFileScreen({ path, size, now }: NotebookFileScreenProps) {
  const read = useNotebookFile(path);
  const clock = useClock(TICK_MS, now);
  const found = "data" in read ? read.data : undefined;
  const [last, setLast] = useState<NotebookFile>();
  if (found !== undefined && found !== last) setLast(found);
  const isRead = read.status !== "reading";
  const { address, folder } = (isRead ? found : last) ?? {};
  const back = useWayBack(folder?.task ?? null);
  const place = isRead && address !== undefined ? placeOf({ address }) : path;
  const shown = folder && { folder, place, isRead };
  const { stands, stand } = useStanding(shown && { ...shown, own: ownOf(shown.folder) });
  useEffect(() => {
    if (place !== path) navigate({ name: "notebook-file", path: place }, { replace: true });
  }, [place, path]);
  const file = folder?.files.find((one) => one.address === address);
  if (!isRead && file === undefined) return <Skeleton label="Loading the file" />;
  const isGone = read.status === "failed" && isMissing(read.code ?? null);
  const problem = read.status === "failed" ? `Couldn't list the files: ${read.message}` : null;
  if (!isGone && folder === undefined) return <ErrorState message={problem ?? ""} />;
  if (isGone || shown === undefined || file === undefined || stands === null) {
    return (
      <PageMessage title={isGone ? "There's no such file in the notebook." : NOT_LISTED}>
        <PageLink to={back.to} going="back">
          {back.name === null ? "Back" : `Back to ${back.name}`}
        </PageLink>
      </PageMessage>
    );
  }
  const { project } = shown.folder;
  const called = calledIn(shown.folder);
  const tree = <Beside {...shown} stands={stands} stand={stand} />;
  return (
    <OpenFile
      list={shown.folder}
      file={file}
      size={size}
      next={isRead ? null : path}
      now={clock}
      problem={problem}
      name={
        <>
          {project !== null && <ProjectLink project={project} />}
          {project !== null && called !== "" && " / "}
          {called}
        </>
      }
      back={
        <WayBack to={back.to}>
          {back.name === null ? (
            "Back"
          ) : (
            <>
              <span className="visually-hidden">Back to </span>
              {back.name}
            </>
          )}
        </WayBack>
      }
      tools={size !== "compact" && <CopyLink />}
      answersOf={shown.folder}
      beside={{
        page: tree,
        over: size === "compact" ? <BesideOnPhone {...shown} now={clock} /> : tree,
      }}
    />
  );
}

/** The way up to every folder of the project: the notebook's first page, with it picked. */
function ProjectLink({ project }: { project: string }) {
  const { pick, find } = useNotebookChoices();
  const take = () => {
    pick({ project });
    find("");
    return false;
  };
  return (
    <LinksTaken value={take}>
      <RouteLink to={{ name: "notebook" }} className="reader-up">
        {project}
      </RouteLink>
    </LinksTaken>
  );
}

/** What a folder is called in its project: nothing for the project's own. */
const calledIn = ({ task, below, project, path }: NotebookFolder): string =>
  task?.shortId ?? (below === "" && project === null ? path : below);

/**
 * The page the person came to this one from and its name, or the task whose folder it is where they
 * came by the file's address: the notebook's first page for a folder of no task. A page with no name to give has none.
 */
function useWayBack(task: NotebookFolder["task"]): { to: Route; name: string | null } {
  const from = useCameFrom();
  const name = useNameOf(from);
  if (from === undefined) {
    if (task === null) return { to: { name: "notebook" }, name: "Notebook" };
    return { to: taskRoute(task.id, task.shortId ?? null), name: task.shortId ?? "the task" };
  }
  const isThis = from.name === "task" && from.id === task?.id;
  return { to: from, name: (isThis ? task.shortId : undefined) ?? name };
}

/** Copies the page's address, where the page can copy. */
function CopyLink() {
  const host = useHost();
  const { show } = useToast();
  if (!host.capabilities.has("copy")) return null;
  const copy = () =>
    host.copy(window.location.href).then(
      () => show("Copied the link."),
      () => show("The link wasn't copied.", { failure: true }),
    );
  return <Button onPress={() => void copy()}>Copy link</Button>;
}
