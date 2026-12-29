import { ResizeEdge } from "@bazhen/web-ui/ResizeEdge.tsx";
import { type ReactNode, type RefObject, useLayoutEffect, useState } from "react";
import { SIZE_CLASS_FROM } from "../../shell/size.ts";
import { LEAST_ANSWERS, LEAST_FILES, useNotebookView } from "../../subjects/notebook-view.ts";

/** The files' and the answers' width until the person drags it, in px. */
const USUAL_FILES = 280;
const USUAL_ANSWERS = 360;

/** The most the answers can have: past it their lines are too long to read. */
const MOST_ANSWERS = 640;

/** The outline's width at the page's other side, in px, as files.css has it. */
const OUTLINE = 220;

/** What the page keeps between them, in px. */
const PAGE = 320;

/** How wide a panel beside the page is, in px, and the edge that is dragged. */
export interface PanelWidth {
  readonly width: number;
  readonly edge: ReactNode;
}

/** What the person wants beside a page. */
interface Wanted {
  readonly hasFiles: boolean;
  readonly hasOutline: boolean;
  /** Whether the page asks for decisions, and whether their answers are to stand beside it. */
  readonly asks: boolean;
  readonly hasAnswers: boolean;
}

/**
 * How wide the files at one side of a page and the answers to its decisions at the other are in the
 * `room` they share with it, each null where it isn't wanted or doesn't fit, and which would fit. A
 * width kept from a wider window is cut to what fits here.
 */
export function useReaderWidths(
  room: RefObject<HTMLElement | null>,
  { hasFiles, hasOutline, asks, hasAnswers }: Wanted,
) {
  const { width, answersWidth, size, sizeAnswers } = useNotebookView();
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
  const fit = {
    // Whether the answers stand there or are put away, so that this changes nothing of the files.
    files: all >= Math.max(SIZE_CLASS_FROM.expanded, asks ? LEAST_FILES + PAGE + LEAST_ANSWERS : 0),
    answers: asks && all >= PAGE + LEAST_ANSWERS,
  };
  const shown = { files: hasFiles && fit.files, answers: hasAnswers && fit.answers };
  const forAnswers = all - PAGE - (shown.files ? LEAST_FILES : 0);
  const answers = shown.answers
    ? cut({
        label: "Width of your answers",
        side: "start",
        kept: answersWidth ?? USUAL_ANSWERS,
        least: LEAST_ANSWERS,
        most: Math.min(MOST_ANSWERS, forAnswers),
        onResize: sizeAnswers,
      })
    : null;
  const files = shown.files
    ? cut({
        label: "Width of the files",
        side: "end",
        kept: width ?? USUAL_FILES,
        least: LEAST_FILES,
        most: Math.max(LEAST_FILES, all - PAGE - (answers?.width ?? (hasOutline ? OUTLINE : 0))),
        onResize: size,
      })
    : null;
  return { files, answers, fit };
}

/** The panel `kept` px wide, or as much of that as there is room for. */
function cut({
  label,
  side,
  kept,
  least,
  most,
  onResize,
}: {
  label: string;
  side: "start" | "end";
  kept: number;
  least: number;
  most: number;
  onResize: (px: number | null) => void;
}): PanelWidth {
  const width = Math.min(kept, most);
  const edge = (
    <ResizeEdge
      label={label}
      side={side}
      size={width}
      least={least}
      most={most}
      onResize={onResize}
      onReset={() => onResize(null)}
    />
  );
  return { width, edge };
}
