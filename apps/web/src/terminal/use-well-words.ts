import type { StreamStatus } from "../client/terminal-stream.ts";
import { useSlow } from "./use-slow.ts";
import { wellWords } from "./words.ts";

/** What the well says over the screen of the view it shows, a first connection only once slow. */
export function useWellWords(status: StreamStatus): string | null {
  const isConnecting = status.kind === "connecting";
  const isSlow = useSlow(isConnecting);
  return isConnecting && !isSlow ? null : wellWords(status);
}
