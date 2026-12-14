import { EventFrame } from "@bazhen/protocol/web";

/**
 * What a frame of the event stream asks of the page: `reset`, the close that follows reads the
 * state again; `changed`, anything else, read the state again now. An event of a type this page
 * doesn't know, as a later daemon's, is a change like any other: the page keeps the stream.
 */
export function heard(data: string): "reset" | "changed" {
  const frame = EventFrame.safeParse(JSON.parse(data));
  return frame.success && frame.data.type === "reset" ? "reset" : "changed";
}
