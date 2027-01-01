import { ResizeEdge } from "@bazhen/web-ui/ResizeEdge.tsx";
import {
  type CSSProperties,
  createContext,
  use,
  useCallback,
  useEffect,
  useMemo,
  useSyncExternalStore,
} from "react";
import { isAtBottom, LEAST_WIDTH, type Panel, standing, usePanels } from "../subjects/panels.ts";
import { defaultFontSize } from "../terminal/font-size.ts";
import { EDGE_PX } from "../terminal/sight.ts";
import { useDevice, useDeviceState } from "./device-settings.ts";

/** How wide each is until resized, of a room of `room` px and for a stylesheet. */
const USUAL_WIDTH = {
  details: { of: () => 372, css: "372px" },
  changes: partOf(50, LEAST_WIDTH.changes),
  shells: partOf(42, LEAST_WIDTH.shells),
} as const;

/** `percent` of a room, and `least` px at the least. */
function partOf(percent: number, least: number) {
  return {
    of: (room: number) => Math.max(least, Math.round((room * percent) / 100)),
    css: `max(${least}px, ${percent}%)`,
  };
}

/** How high Shells are at the bottom until resized, as a part of the room. */
export const USUAL_HEIGHT = 0.38;

const NAMES = { details: "Details", changes: "Changes", shells: "Shells" } as const;

/** What a terminal beside a panel keeps: its columns, each `CELL` of its text's size, and its edge on both sides. */
const COLUMNS = 60;
const CELL = 0.6;

/** The least width of a terminal beside a panel, in px, with text of `fontSize` px. */
export const leastTerminal = (fontSize: number) =>
  Math.ceil(COLUMNS * CELL * fontSize + 2 * EDGE_PX);

/** What a terminal and its panels stand in, or another screen and the column beside it. */
export interface Room {
  /** Whose width it has; null until that is on the page. */
  readonly element: HTMLElement | null;
  /** The width the terminal, or what is in its place, keeps beside a panel, in px. */
  readonly leastTerminal: number;
}

/** The room a screen is in; null where a panel has no place beside its terminal, as in a compact window. */
export const RoomContext = createContext<Room | null>(null);

/** The room `element` is, for terminals with the text this device gives them. */
export function useRoom(element: HTMLElement | null): Room {
  const { fontSize } = useDeviceState(useDevice()).settings.terminal;
  const least = leastTerminal(fontSize ?? defaultFontSize());
  return useMemo(() => ({ element, leastTerminal: least }), [element, least]);
}

/**
 * What `pick` makes of the width a room has, and of the most a panel in it can have, in px, rendering
 * again as that changes.
 */
function useOfWidth<T extends number | boolean>(
  room: Room | null,
  pick: (width: number, most: number) => T,
): T {
  const { element = null, leastTerminal: least = 0 } = room ?? {};
  const watch = useCallback(
    (wake: () => void) => {
      if (element === null) return () => undefined;
      const observer = new ResizeObserver(wake);
      observer.observe(element);
      return () => observer.disconnect();
    },
    [element],
  );
  return useSyncExternalStore(watch, () => {
    const width = element?.clientWidth ?? 0;
    return pick(width, width - least);
  });
}

/** How large the panels beside the terminal are, for the grid they and it are in. */
export type PanelRoomStyle = CSSProperties & {
  readonly "--panel-width": string;
  readonly "--least-terminal": string;
  readonly "--panel-height": string;
};

export function usePanelRoomStyle(room: Room): PanelRoomStyle {
  const { right, widths, shells } = usePanels();
  const panel = right ?? "details";
  const width = widths[panel];
  return {
    "--panel-width": width === null ? USUAL_WIDTH[panel].css : `${width}px`,
    "--least-terminal": `${room.leastTerminal}px`,
    "--panel-height": shells.height === null ? `${USUAL_HEIGHT * 100}%` : `${shells.height}px`,
  };
}

/** Where a panel stands that there is none of. */
const NOWHERE = { isShown: false, isFull: false };

export interface PanelRoomFit {
  /** Whether there is no such panel here, whatever was opened elsewhere. */
  isOff?: boolean;
  /** Whether the panel is open until the person has said. */
  readonly isUsual?: boolean;
  /** Whether Shells fit under the terminal; where that isn't known, they are taken not to. */
  readonly hasHeight?: boolean;
}

/**
 * How `panel` stands in `room`, and what changes that. One rule says whether it has room: the
 * terminal keeps its columns, or its rows over Shells, and the panel its least size.
 */
export function usePanel(
  panel: Panel,
  room: Room | null,
  { isUsual = false, hasHeight = false, isOff = false }: PanelRoomFit = {},
) {
  const { over, right, shells, ...panels } = usePanels();
  const state = { over, right, shells };
  const fits = (one: Panel, hasWidth: boolean) => (isAtBottom(state, one) ? hasHeight : hasWidth);
  const other = over?.panel ?? panel;
  const hasWidth = useOfWidth(room, (_, most) => most >= LEAST_WIDTH[panel]);
  const hasRoom = fits(panel, hasWidth);
  const hasOther = fits(
    other,
    useOfWidth(room, (_, most) => most >= LEAST_WIDTH[other]),
  );
  const { isShown, isFull } = isOff ? NOWHERE : standing(state, panel, { hasRoom, isUsual });
  // Shells asked for without the height for them are over the terminal until there is. Only what
  // knows the height can say so, for the shell to know that they aren't over its Details.
  const isSettled = isAtBottom(state, panel) && hasRoom && over?.panel === panel && !isFull;
  // Left over the terminal by another agent, which had one.
  const isLeftOver = isOff && over?.panel === panel;
  const { uncover } = panels;
  useEffect(() => {
    if (isSettled || isLeftOver) uncover();
  }, [isSettled, isLeftOver, uncover]);
  /** Whether an open panel, this or another, is over the terminal. */
  const isCovering = standing(state, other, { hasRoom: hasOther }).isFull && over !== null;
  return {
    isShown,
    isFull,
    /** Whether it can be seen: another that is over the terminal is over this too. */
    isSeen: isShown && (isFull || !isCovering),
    /** Beside the terminal, with an edge to drag. */
    isBeside: isShown && !isFull,
    hasRoom,
    hasWidth,
    place: isAtBottom(state, panel) ? ("bottom" as const) : ("right" as const),
    isCovering,
    open: () => panels.open(panel, hasRoom),
    close: () => panels.close(panel),
    /** Gives it the whole room, or its own size back; undefined where it has one size. */
    resize: hasRoom ? () => (isFull ? panels.open(panel, hasRoom) : panels.fill(panel)) : undefined,
    move: panels.move,
    uncover,
  };
}

/** The edge between the terminal and `panel` at its right, which resizes the panel. */
export function PanelEdge({ panel }: { panel: Panel }) {
  const { widths, size } = usePanels();
  return (
    <WidthEdge
      label={`Width of ${NAMES[panel]}`}
      room={use(RoomContext)}
      width={widths[panel]}
      usual={USUAL_WIDTH[panel].of}
      least={LEAST_WIDTH[panel]}
      onSize={(next) => size(panel, next)}
    />
  );
}

/** The column beside the text on a task's page: its width until resized, and what the text keeps, in px. */
const TASK_USUAL = 340;
const TASK_TEXT = 480;

type TaskSideStyle = CSSProperties & {
  readonly "--task-side": string;
  readonly "--least-task-side": string;
  readonly "--least-task-text": string;
};

/** How wide that column is in `room`, for the grid it and the text are in, and the edge between them. */
export function useTaskSide(room: HTMLElement | null) {
  const { widths, sizeTask } = usePanels();
  const least = LEAST_WIDTH.task;
  const style: TaskSideStyle = {
    "--task-side": `${widths.task ?? TASK_USUAL}px`,
    "--least-task-side": `${least}px`,
    "--least-task-text": `${TASK_TEXT}px`,
  };
  const edge = (
    <WidthEdge
      label="Width of what is beside the text"
      room={{ element: room, leastTerminal: TASK_TEXT }}
      width={widths.task}
      usual={() => TASK_USUAL}
      least={least}
      onSize={sizeTask}
    />
  );
  return { style, edge };
}

type WidthEdgeProps = {
  label: string;
  room: Room | null;
  /** As wide as it was made; null for the usual width, which `usual` has for a room's. */
  width: number | null;
  usual: (room: number) => number;
  least: number;
  onSize: (px: number | null) => void;
};

/** The edge of a column at the right of `room`, no wider than leaves the rest of that its least. */
function WidthEdge({ label, room, width, usual, least, onSize }: WidthEdgeProps) {
  const first = useOfWidth(room, usual);
  const most = useOfWidth(room, (_, px) => Math.max(least, px));
  return (
    <ResizeEdge
      label={label}
      size={Math.min(width ?? first, most)}
      least={least}
      most={most}
      onResize={onSize}
      onReset={() => onSize(null)}
    />
  );
}
