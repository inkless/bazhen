import { use, useCallback } from "react";
import type { GridSize, StreamEnv } from "../client/terminal-stream.ts";
import { StreamsContext } from "./streams.ts";

const rooms = new WeakMap<StreamEnv, GridSize>();

/** Remembers the room a terminal on the page has, whatever size its program is. */
export function keepLastRoom(env: StreamEnv, room: GridSize): void {
  rooms.set(env, room);
}

/** Reads the room the page last had for a terminal. */
export type LastRoom = () => GridSize | undefined;

/**
 * Reads the room the page last had for a terminal, which one opened next will likely have; none
 * before the page has shown one.
 */
export function useLastRoom(): LastRoom {
  const env = use(StreamsContext);
  return useCallback(() => (env === null ? undefined : rooms.get(env)), [env]);
}
