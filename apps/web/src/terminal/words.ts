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
  if (status.kind === "reconnecting") return "Reconnecting…";
  if (status.kind === "attached") {
    // What a view that doesn't drive types would take over, so only a driver's keys are at risk.
    return status.late && status.driving ? "Checking the connection…" : null;
  }
  if (status.why === "closed") return "The terminal has closed.";
  return status.why === "refused"
    ? `The daemon refused this view: ${status.message}`
    : "The daemon sent something this page can't read. Reload the page to try again.";
}
