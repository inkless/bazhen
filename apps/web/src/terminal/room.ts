import type { GridSize, StreamEnv } from "../client/terminal-stream.ts";

/** How long a new size must hold, attached, before the terminal is asked to take it. */
export const ROOM_HELD_MS = 250;

/**
 * Passes on how much room the view has, as the terminal should hear of it. Until the view first
 * attaches that is at once, for its hello. Attached, it is once a size has held, as a window
 * being dragged passes through many. While its socket is lost it is not at all: the shell's
 * banner takes room exactly then, and gives it back once the daemon is, so passing it on would
 * resize the program twice each time the daemon restarts.
 */
export function followRoom(
  env: Pick<StreamEnv, "setTimeout" | "clearTimeout">,
  tell: (size: GridSize) => void,
) {
  let state: "opening" | "attached" | "away" = "opening";
  let room: GridSize | null = null;
  let holding: number | null = null;
  const stop = () => {
    if (holding !== null) env.clearTimeout(holding);
    holding = null;
  };
  const hold = () => {
    stop();
    holding = env.setTimeout(() => {
      holding = null;
      if (room !== null) tell(room);
    }, ROOM_HELD_MS);
  };
  return {
    measured(size: GridSize): void {
      if (room !== null && room.cols === size.cols && room.rows === size.rows) return;
      room = size;
      if (state === "opening") tell(size);
      else if (state === "attached") hold();
    },
    attached(now: boolean): void {
      if (now === (state === "attached")) return;
      if (now) {
        state = "attached";
        hold();
      } else if (state === "attached") {
        state = "away";
        stop();
      }
    },
    stop,
  };
}
