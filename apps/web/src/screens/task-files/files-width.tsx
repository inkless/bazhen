import { ResizeEdge } from "@bazhen/web-ui/ResizeEdge.tsx";
import { type RefObject, useLayoutEffect, useState } from "react";
import { SIZE_CLASS_FROM } from "../../shell/size.ts";
import { LEAST_FILES, useNotebookView } from "../../subjects/notebook-view.ts";

/** The files' width until the person drags it, in px. */
const USUAL = 280;

/** The outline's width at the page's other side, in px, as files.css has it. */
const OUTLINE = 220;

/** What the page keeps beside them and its outline, in px. */
const PAGE = 400;

/** The width of the answers to a page's decisions at its other side, in px, as answers.css has it. */
const ANSWERS = 380;

/**
 * How wide the files beside a page are in the `room` they share with it, null where it is too narrow
 * for both, and the edge that is dragged. A width kept from a wider window is cut to what fits here.
 * And whether the answers to its decisions, where it `asks` for any, fit at its other side.
 */
export function useFilesWidth(
  room: RefObject<HTMLElement | null>,
  { hasOutline, asks }: { readonly hasOutline: boolean; readonly asks: boolean },
) {
  const { width: kept, size } = useNotebookView();
  const [all, setAll] = useState(0);
  useLayoutEffect(() => {
    const { current: element } = room;
    if (element === null) return undefined;
    const measure = () => setAll(element.clientWidth);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [room]);
  const isAskedBeside = asks && all >= LEAST_FILES + PAGE + ANSWERS;
  if (all < SIZE_CLASS_FROM.expanded) return { files: null, isAskedBeside };
  const other = isAskedBeside ? ANSWERS : hasOutline ? OUTLINE : 0;
  const most = Math.max(LEAST_FILES, all - other - PAGE);
  const width = Math.min(kept ?? USUAL, most);
  const files = {
    width,
    edge: (
      <ResizeEdge
        label="Width of the files"
        side="end"
        size={width}
        least={LEAST_FILES}
        most={most}
        onResize={size}
        onReset={() => size(null)}
      />
    ),
  };
  return { files, isAskedBeside };
}
