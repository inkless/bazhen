import { Button } from "@bazhen/web-ui/Button.tsx";
import { type Ref, useId, useState } from "react";
import { RouteLink } from "../../shell/router.tsx";
import type { OpenedFile } from "../../subjects/notebook-opened.ts";
import { ago } from "../fleet/line.ts";
import { ListSection } from "../list/ListPage.tsx";
import { fileName } from "../page-name.ts";
import { fileRoute } from "../task-files/folder.ts";
import "../tasks/tasks.css";
import "./opened-last.css";

export type OpenedLastProps = {
  files: readonly OpenedFile[];
  /** The clock their ages are counted to. */
  now: number;
  onClear: () => Promise<void>;
  /** Pressing in it leaves focus where it is, for what is there only while that stays. */
  keepsFocus?: boolean;
  ref?: Ref<HTMLDivElement>;
};

/** The pages the person opened last, each a way back to it. */
export function OpenedLast({ files, now, onClear, keepsFocus = false, ref }: OpenedLastProps) {
  const id = useId();
  const [clearing, setClearing] = useState<"pending" | { readonly why: string } | null>(null);
  const clear = () => {
    setClearing("pending");
    onClear().then(
      () => setClearing(null),
      (error: unknown) => setClearing({ why: error instanceof Error ? error.message : "" }),
    );
  };
  return (
    <div
      ref={ref}
      className="opened-last"
      role="presentation"
      onMouseDown={(event) => {
        if (keepsFocus) event.preventDefault();
      }}
    >
      <ListSection
        id={id}
        title="Opened last"
        more={
          <Button
            variant="link"
            aria-label="Clear what was opened last"
            isPending={clearing === "pending"}
            onPress={clear}
          >
            Clear
          </Button>
        }
      >
        {typeof clearing === "object" && clearing !== null && (
          <p role="alert">{`Couldn't clear it: ${clearing.why}`}</p>
        )}
        <ul className="task-rows">
          {files.map((file) => (
            <li key={file.address}>
              <OpenedRow file={file} now={now} />
            </li>
          ))}
        </ul>
      </ListSection>
    </div>
  );
}

function OpenedRow({ file, now }: { file: OpenedFile; now: number }) {
  const { path, says, task, project, openedAt } = file;
  // A page says nothing of its own where that is what its task is called.
  const title = says ?? task?.title ?? fileName(path);
  const of = task === null ? (project ?? "No project") : task.shortId;
  return (
    <div className="task-row">
      <RouteLink to={fileRoute(file)} className="task-row-title">
        {title}
      </RouteLink>
      <span className="task-row-under">
        {[of, title !== path && path].filter(Boolean).join(" · ")}
      </span>
      <time className="task-row-age" dateTime={openedAt}>
        {ago(openedAt, now)}
      </time>
    </div>
  );
}
