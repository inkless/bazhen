import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import type { StreamEnv } from "../client/terminal-stream.ts";
import { type LastRoom, useLastRoom } from "./last-room.ts";
import { StreamsContext } from "./streams.ts";

/** What a widget over `env` reads the last room with. */
export function lastRoomReader(env: StreamEnv | null): LastRoom {
  const read: LastRoom[] = [];
  const Probe = () => {
    read.push(useLastRoom());
    return null;
  };
  const root = createRoot(document.createElement("div"));
  act(() => root.render(createElement(StreamsContext, { value: env }, createElement(Probe))));
  act(() => root.unmount());
  const [first] = read;
  if (first === undefined) throw new Error("the probe never rendered");
  return first;
}
