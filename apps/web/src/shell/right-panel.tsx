import { ResizeEdge } from "@bazhen/web-ui/ResizeEdge.tsx";
import {
  type CSSProperties,
  createContext,
  use,
  useCallback,
  useMemo,
  useSyncExternalStore,
} from "react";
import { LEAST_WIDTH, type RightPanel, standing, usePanels } from "../subjects/panels.ts";
import { defaultFontSize } from "../terminal/font-size.ts";
import { EDGE_PX } from "../terminal/sight.ts";
import { useDevice, useDeviceState } from "./device-settings.ts";

/** How wide each is until resized, of a room of `room` px and for a stylesheet: Changes have half of it. */
const USUAL_WIDTH = {
  details: { of: () => 372, css: "372px" },
  changes: {
    of: (room: number) => Math.max(LEAST_WIDTH.changes, Math.round(room / 2)),
    css: `max(${LEAST_WIDTH.changes}px, 50%)`,
  },
} as const;

const NAMES = { details: "Details", changes: "Changes" } as const;

/** What a terminal beside a panel keeps: its columns, each `CELL` of its text's size, and its edge on both sides. */
const COLUMNS = 60;
const CELL = 0.6;

/** The least width of a terminal beside a panel, in px, with text of `fontSize` px. */
export const leastTerminal = (fontSize: number) =>
  Math.ceil(COLUMNS * CELL * fontSize + 2 * EDGE_PX);

/** What a terminal and its panels stand in. */
export interface Room {
  /** Whose width it has; null until that is on the page. */
  readonly element: HTMLElement | null;
  /** The width the terminal keeps beside a panel, in px. */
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

/** How wide the panel at the right is, for the grid it and the terminal are in. */
export type PanelRoomStyle = CSSProperties & {
  readonly "--panel-width": string;
  readonly "--least-terminal": string;
};

export function usePanelRoomStyle(room: Room): PanelRoomStyle {
  const { right, widths } = usePanels();
  const panel = right ?? "details";
  const width = widths[panel];
  return {
    "--panel-width": width === null ? USUAL_WIDTH[panel].css : `${width}px`,
    "--least-terminal": `${room.leastTerminal}px`,
  };
}

/**
 * Where `panel` stands in `room`, and what changes that. One rule says whether it has room: the
 * terminal keeps its columns, and the panel its least width.
 */
export function useRightPanel(panel: RightPanel, room: Room | null, isUsual = false) {
  const { over, right, ...panels } = usePanels();
  const other = right ?? panel;
  const hasRoom = useOfWidth(room, (_, most) => most >= LEAST_WIDTH[panel]);
  const hasOther = useOfWidth(room, (_, most) => most >= LEAST_WIDTH[other]);
  const { isShown, isFull } = standing({ over, right }, panel, { hasRoom, isUsual });
  return {
    isShown,
    isFull,
    /** Beside the terminal, with an edge to drag. */
    isBeside: isShown && !isFull,
    hasRoom,
    /** Whether the open panel, this or another, is over the terminal. */
    isCovering: standing({ over, right }, other, { hasRoom: hasOther }).isFull,
    open: () => panels.open(panel, hasRoom),
    close: panels.close,
    /** Gives it the whole room, or its own size back; undefined where it has one size. */
    resize: hasRoom ? () => (isFull ? panels.open(panel, hasRoom) : panels.fill(panel)) : undefined,
    uncover: panels.uncover,
  };
}

/** The edge between the terminal and `panel`, which resizes the panel. */
export function PanelEdge({ panel }: { panel: RightPanel }) {
  const { widths, size } = usePanels();
  const room = use(RoomContext);
  const usual = useOfWidth(room, USUAL_WIDTH[panel].of);
  const least = LEAST_WIDTH[panel];
  const most = useOfWidth(room, (_, px) => Math.max(least, px));
  return (
    <ResizeEdge
      label={`Width of ${NAMES[panel]}`}
      width={Math.min(widths[panel] ?? usual, most)}
      least={least}
      most={most}
      onResize={(next) => size(panel, next)}
      onReset={() => size(panel, null)}
    />
  );
}
