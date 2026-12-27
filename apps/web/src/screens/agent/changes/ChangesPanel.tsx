import { Button } from "@bazhen/web-ui/Button.tsx";
import { EmptyState } from "@bazhen/web-ui/EmptyState.tsx";
import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Landmark } from "@bazhen/web-ui/Landmark.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import {
  lazy,
  type ReactNode,
  type RefObject,
  Suspense,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { PanelCorner } from "../../../shell/PanelCorner.tsx";
import { AgentLabel } from "../../../subjects/agent-name.tsx";
import type { AgentChangesResponse, ChangesState } from "../../../subjects/changes.ts";
import { useComments } from "../../../subjects/comments.ts";
import type { ChangesCode as Lines, ChangesCodeHandle, ChangesCodeProps } from "./ChangesCode.tsx";
import { CommentsBar } from "./Comments.tsx";
import { FileCounts } from "./FileCounts.tsx";
import {
  type FileAt,
  type FileRow,
  countsOf,
  failedIn,
  filesWord,
  movedTo,
  rowsOf,
  unlisted,
} from "./files.ts";
import { type SentTo, useSending } from "./sending.ts";
import "./changes.css";

/** What stands for the lines where the code that draws them couldn't be loaded. */
const NotLoaded: typeof Lines = () => (
  <div className="changes-said">
    <ErrorState message="What shows the changes couldn't be loaded. Load the page again." />
  </div>
);

/** Loaded once changes are first shown: most visits to the page need none of it. */
const ChangesCode = lazy(() =>
  import("./ChangesCode.tsx").then(
    ({ ChangesCode: loaded }) => ({ default: loaded }),
    () => ({ default: NotLoaded }),
  ),
);

const Loading = () => (
  <div className="changes-said">
    <Skeleton label="Loading the changes" />
  </div>
);

/** The files, to go to one: its name, its folder and its counts, under its repository's name. */
function FileList({
  rows,
  read,
  onOpen,
}: {
  rows: readonly FileRow[];
  /** The file being read. */
  read: string | null;
  onOpen: (id: string) => void;
}) {
  const current = rows.some(({ id }) => id === read) ? read : rows[0]?.id;
  return (
    <nav className="changes-files" aria-label="Changed files">
      {rows.map(({ id, file, name, folder, heads }) => (
        <div key={id}>
          {heads !== null && <p className="changes-files-repository">{heads.name}</p>}
          <button
            type="button"
            className="changes-files-one"
            aria-current={id === current || undefined}
            title={file.path}
            onClick={() => onOpen(id)}
          >
            <span className="changes-files-name">{name}</span>
            <FileCounts added={file.added ?? 0} removed={file.removed ?? 0} />
            {folder !== "" && <span className="changes-files-folder">{folder}</span>}
          </button>
        </div>
      ))}
    </nav>
  );
}

/** The changed files' lines, with a list of the files beside them where they have the room. */
function ChangedFiles({
  rows,
  isListed,
  ...comments
}: Omit<ChangesCodeProps, "onRead" | "ref"> & { isListed: boolean }) {
  const code = useRef<ChangesCodeHandle>(null);
  const [read, setRead] = useState<string | null>(null);
  return (
    <div className="changes-body">
      {isListed && <FileList rows={rows} read={read} onOpen={(id) => code.current?.goTo(id)} />}
      <Suspense
        fallback={
          <div className="changes-said" aria-busy="true">
            <Skeleton label="Loading the changes" />
          </div>
        }
      >
        <ChangesCode rows={rows} {...comments} onRead={isListed ? setRead : undefined} ref={code} />
      </Suspense>
    </div>
  );
}

/** Why there is no file to show. */
function NoFiles({ data, agent }: { data: AgentChangesResponse; agent: string }) {
  const label = <AgentLabel label={agent} />;
  if (!data.inRepository && data.repositories.length === 0) {
    return (
      <EmptyState title="Not in a git repository">
        Changes are read from git, and {label} works in {data.folder}, which isn't in a repository.
      </EmptyState>
    );
  }
  return (
    <EmptyState title="Nothing changed yet">
      What {label} changes in its folder shows here.
    </EmptyState>
  );
}

export type ChangesPanelProps = Pick<ChangesState, "data" | "failure" | "isReading"> &
  SentTo & {
    /** It has the whole room, and so lists its files. */
    isFull: boolean;
    onReload: () => void;
    /** Whether it has room beside the terminal; without it, it has the whole room and no other size. */
    hasRoom?: boolean;
    /** What resizes it, where it is beside the terminal. */
    edge?: ReactNode;
    /** Gives it the whole room, or gives it its own size back; left out where it has one size. */
    onResize?: (() => void) | undefined;
    /** Puts it away; left out where it is a tab. */
    onHide?: (() => void) | undefined;
    ref?: RefObject<HTMLElement | null>;
  };

/** The files with comments that `data` doesn't list: the same array for as long as they are. */
function useKept(data: AgentChangesResponse | null, files: readonly FileAt[]): readonly FileAt[] {
  const key = JSON.stringify(data === null ? [] : unlisted(data, files));
  return useMemo((): FileAt[] => JSON.parse(key), [key]);
}

/** What an agent changed in the code since its work began, committed or not, to comment on. */
export function ChangesPanel({
  agentId,
  agent,
  terminalId,
  onTerminal,
  data,
  failure,
  isReading,
  isFull,
  hasRoom = true,
  edge,
  onReload,
  onResize,
  onHide,
  ref,
}: ChangesPanelProps) {
  const { comments, draft, isKept, act } = useComments(agentId);
  const sending = useSending(
    { agentId, agent, terminalId, onTerminal },
    { comments, draft, data },
    act,
  );
  useLayoutEffect(() => {
    if (data !== null) act.follow((at) => movedTo(data, at));
  }, [data, act]);
  const places = [...comments, ...(draft === null ? [] : [draft])].map(({ at }) => at);
  const kept = useKept(data, places);
  const rows = useMemo(() => (data === null ? [] : rowsOf(data, kept)), [data, kept]);
  const failed = data === null ? [] : failedIn(data);
  const counts = countsOf(data?.repositories.flatMap(({ files }) => files) ?? []);
  return (
    <Landmark
      as="section"
      role="region"
      label="Changes"
      className="changes right-panel"
      data-full={isFull || undefined}
      data-over={!hasRoom || undefined}
      tabIndex={-1}
      {...(ref !== undefined && { ref })}
    >
      {edge}
      <div className="changes-head">
        {onHide !== undefined && <h2>Changes</h2>}
        <span className="changes-sum">
          {counts.files > 0 && (
            <>
              {filesWord(counts.files)} <FileCounts {...counts} />
            </>
          )}
        </span>
        <Button size="sm" variant="quiet" isPending={isReading && data !== null} onPress={onReload}>
          Reload
        </Button>
        {onHide !== undefined && (
          <PanelCorner
            panel="Changes"
            action="changes.toggle"
            size={onResize && rows.length > 0 ? { isFull, onToggle: onResize } : undefined}
            onHide={onHide}
          />
        )}
      </div>
      {(failure !== null || failed.length > 0) && (
        <div className="changes-failed">
          {failure !== null && <ErrorState message={`Couldn't read what changed: ${failure}`} />}
          {failed.map(({ folder, name, failed: why }) => (
            <ErrorState key={folder} message={`Couldn't read what changed in ${name}: ${why}`} />
          ))}
        </div>
      )}
      {data === null ? (
        failure === null && <Loading />
      ) : rows.length > 0 ? (
        <ChangedFiles
          key={agentId}
          rows={rows}
          comments={comments}
          draft={draft}
          act={act}
          isListed={isFull && onHide !== undefined}
        />
      ) : (
        failed.length === 0 && (
          <div className="changes-said" data-empty>
            <NoFiles data={data} agent={agent.label} />
          </div>
        )
      )}
      {(comments.length > 0 || !isKept || sending.send?.status === "sent") && (
        <CommentsBar count={comments.length} isKept={isKept} sending={sending} />
      )}
    </Landmark>
  );
}
