import { useCallback, useMemo, useRef } from "react";
import { NotebookContext } from "../../shell/addresses.ts";
import { detailsPaneAround } from "../../shell/ScrollPane.tsx";
import { putOn } from "../../shell/keys/stops.ts";
import { focusOpened, lastPress } from "../../shell/terminal-focus.ts";
import { useAskedPages } from "../../subjects/asked-pages.ts";
import type { NamedTask } from "../../subjects/tasks.ts";
import { useNeedsYou } from "../../subjects/needs-you.ts";
import { useShown } from "../live.ts";
import { NeedRowView } from "./NeedRowView.tsx";
import { AT_AGENT } from "./card-place.ts";
import { useDrawnRows } from "./drawn-rows.ts";
import { useLeftFocus } from "./left-focus.ts";
import { useMovedRows } from "./moved-rows.ts";
import { useBoxShown } from "./use-box-shown.ts";
import "./needs-you.css";

/** The task stands under the cards, so no card says it. */
const NO_TASKS: ReadonlyMap<string, NamedTask> = new Map();

const NO_ROWS: readonly [] = [];

const aroundDetails = (place: HTMLElement) => detailsPaneAround(place)?.parentElement ?? null;

/**
 * The cards of Needs you that are about the agent `id`, for the top of its Details, and nothing where
 * none is open. They come and go while its terminal is typed in, and take no focus then. Once the one
 * that has it goes, somebody at the keys is on the next card; else the terminal has focus again.
 *
 * They are out of sight unless `isShown`, with what is written in them kept. One that comes into sight,
 * as Details open on it too, takes no click at first: the press may have been meant for what was there.
 */
export function AgentNeeds({ id, now, isShown }: { id: string; now: number; isShown: boolean }) {
  const shown = useShown(useNeedsYou());
  const pages = useAskedPages();
  const drawn = useDrawnRows(shown);
  const rows = useMemo(() => (drawn ?? []).filter(({ row }) => row.agentId === id), [drawn, id]);
  const place = useRef<HTMLDivElement>(null);
  const goOn = useCallback(
    (to: HTMLElement | undefined) => {
      if (to !== undefined && lastPress() === "key") putOn(to);
      else focusOpened({ name: "agent", id });
    },
    [id],
  );
  const left = useLeftFocus(rows, place, goOn);
  const early = useMovedRows(isShown ? rows : NO_ROWS, NO_TASKS, place, detailsPaneAround, NO_ROWS);
  useBoxShown(place, aroundDetails);
  return (
    <div ref={place} className="agent-needs" hidden={!isShown} {...left.handlers}>
      {shown !== undefined && rows.length > 0 && (
        <NotebookContext value={shown.notebook}>
          <ul className="needs-list" aria-label="Needs you">
            {rows.map(({ row, ended }) => (
              <NeedRowView
                key={row.id}
                row={row}
                ended={ended}
                task={undefined}
                page={pages.get(row.id)}
                now={now}
                early={early}
                place={AT_AGENT}
              />
            ))}
          </ul>
        </NotebookContext>
      )}
    </div>
  );
}
