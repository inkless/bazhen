import { ResizeEdge } from "@bazhen/web-ui/ResizeEdge.tsx";
import { type CSSProperties, useState, useSyncExternalStore } from "react";
import { useHost } from "../host/hooks.ts";
import { defaultFontSize } from "../terminal/font-size.ts";
import { EDGE_PX } from "../terminal/sight.ts";
import { useDevice, useDeviceState } from "./device-settings.ts";
import { onWindowResize } from "./size.ts";

const KEY = "bazhen.detailsWidth";

/** How wide Details are in a large window, in px: until the person says, and at the least. */
export const DETAILS_WIDTH = { usual: 372, least: 320 } as const;

/** The rail's width in a large window, as shell.css has it. */
const RAIL_WIDTH = 340;

/** What a terminal beside Details keeps: its columns, each `CELL` of its text's size, and its edge on both sides. */
const COLUMNS = 60;
const CELL = 0.6;

type Beside = {
  readonly isRailShown: boolean;
  /** The size of a terminal's text, in px. */
  readonly fontSize: number;
};

/** The widest Details can be in a window `width` wide: never less than they are until resized. */
export function widestDetails(width: number, { isRailShown, fontSize }: Beside): number {
  const terminal = COLUMNS * CELL * fontSize + 2 * EDGE_PX;
  const left = width - (isRailShown ? RAIL_WIDTH : 0) - terminal;
  return Math.max(DETAILS_WIDTH.usual, Math.floor(left));
}

/** A stored width, or null for none that can be used. */
export function parseWidth(stored: string | null): number | null {
  const width = Number(stored ?? Number.NaN);
  return Number.isInteger(width) && width >= DETAILS_WIDTH.least ? width : null;
}

export type DetailsWidth = Beside & {
  /** As drawn: what was asked for, or as much of it as this window has room for. */
  readonly width: number;
  /** That, for the frame's stylesheet. */
  readonly style: CSSProperties & { readonly "--details-width": string };
  /** Keeps a width on this device; null brings the usual one back. */
  readonly ask: (width: number | null) => void;
};

/** The one width of every screen's Details. */
export function useDetailsWidth(isRailShown: boolean): DetailsWidth {
  const { storage } = useHost();
  const { fontSize } = useDeviceState(useDevice()).settings.terminal;
  const beside = { isRailShown, fontSize: fontSize ?? defaultFontSize() };
  const [asked, setAsked] = useState(() => parseWidth(storage.read(KEY)));
  const width = useSyncExternalStore(onWindowResize, () =>
    Math.min(asked ?? DETAILS_WIDTH.usual, widestDetails(window.innerWidth, beside)),
  );
  const ask = (next: number | null) => {
    setAsked(next);
    storage.write(KEY, next === null ? null : String(next));
  };
  return { ...beside, width, style: { "--details-width": `${width}px` }, ask };
}

/** The edge between the centre and Details, which resizes them. */
export function DetailsEdge({ width, ask, ...beside }: DetailsWidth) {
  const most = useSyncExternalStore(onWindowResize, () => widestDetails(window.innerWidth, beside));
  return (
    <ResizeEdge
      label="Width of Details"
      width={width}
      least={DETAILS_WIDTH.least}
      most={most}
      onResize={ask}
      onReset={() => ask(null)}
    />
  );
}
