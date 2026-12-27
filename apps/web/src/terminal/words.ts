import type { BufferText } from "./buffer-text.ts";
import { type Uncopied, beginning } from "./clipboard-write.ts";
import type { Follow } from "./follow.ts";
import type { LinkShown } from "./links.ts";
import type { Sight } from "./sight.ts";
import type { GridSize, StreamStatus } from "../client/terminal-stream.ts";

/** Who drives, for a view that doesn't while another does; else null. */
export function drivenWords(status: StreamStatus, grid: GridSize | null): string | null {
  if (status.kind !== "attached" || status.driving || status.driven === null) return null;
  const who = `Driven from ${status.driven.device ?? "another view"}`;
  return grid === null ? who : `${who} · ${grid.cols}×${grid.rows}`;
}

/** What the well says over the terminal's screen, or null when the screen says it all. */
export function wellWords(status: StreamStatus): string | null {
  if (status.kind === "connecting") return "Connecting…";
  if (status.kind === "reconnecting") {
    return status.why === null ? "Reconnecting…" : `Reconnecting…\n${status.why}`;
  }
  if (status.kind === "attached") {
    // What a view that doesn't drive types would take over, so only a driver's keys are at risk.
    return status.late && status.driving ? "Checking the connection…" : null;
  }
  if (status.why === "closed") return "The terminal has closed.";
  return status.why === "refused"
    ? `The daemon refused this view: ${status.message}`
    : "The daemon sent something this page can't read. Reload the page to try again.";
}

/**
 * What the status row says of the view's place in the output, or null with nothing to follow or on
 * a program's alternate screen, where the program may have scrolled back.
 */
export function followWords(
  status: StreamStatus,
  { following, behind, alternate }: Follow,
): string | null {
  if (alternate) return null;
  if (!following) return behind > 0 ? "Position held · new output below" : "Position held";
  return status.kind === "attached" ? "Following new output" : null;
}

/** The button that goes back to the newest output, for a view scrolled back from it. */
export function liveWords({ behind }: Follow): string {
  if (behind === 0) return "Back to live ↓";
  return `${behind} new ${behind === 1 ? "line" : "lines"} · Live ↓`;
}

/**
 * The grid's size in the status row, and how this view shows it when another drives. Of a grid that
 * is this view's own it says no more, so that taking the terminal over moves nothing in the row.
 */
export function gridWords(
  status: StreamStatus,
  grid: GridSize | null,
  sight: Sight,
): string | null {
  if (status.kind !== "attached" || grid === null) return null;
  const size = `${grid.cols}×${grid.rows}`;
  if (status.driving) return size;
  const how = [
    ...(sight.scaled ? ["scaled"] : []),
    ...(sight.clipped && !sight.byHand ? ["follows the cursor"] : []),
  ];
  return how.length === 0 ? size : `${size} · ${how.join(", ")}`;
}

/** What the notice says of a copy that didn't reach the clipboard, with how its text begins. */
export function uncopiedWords(uncopied: Uncopied): string {
  if (uncopied === "too long") return "Not copied: the text is longer than 1 MB.";
  const text = `“${beginning(uncopied.text)}”`;
  return uncopied.canCopy
    ? `Not copied yet: ${text}`
    : `Not copied, as this page can't use the clipboard: ${text}`;
}

/** What opens each link that isn't opened by a plain click, or by the button beside its address. */
const OPENS_BY = {
  click: "",
  button: "",
  ctrl: "Ctrl+click opens ",
  cmd: "⌘-click opens ",
} as const;

/** How much of an address is said after its site, in characters. */
const MOST_AFTER_SITE = 120;

/**
 * What is said of a link before it is opened: its address, whose site is always whole, as its start
 * alone can pass for another's.
 */
export function linkWords({ address, by }: LinkShown): string {
  const most = new URL(address).origin.length + MOST_AFTER_SITE;
  const said = address.length > most ? `${address.slice(0, most)}…` : address;
  return `${OPENS_BY[by]}${said}`;
}

/** What the sheet with a terminal's text says of what isn't in it, or null when it all is. */
export function takenWords({ text, fullScreen, isCut }: BufferText): string | null {
  if (text === "") return "This terminal has no text yet.";
  if (fullScreen) {
    return "Only what is on the screen. To copy something earlier, close this and scroll to it first.";
  }
  return isCut ? "Only the latest lines. Older ones are left out." : null;
}
