import { useEffect, useState } from "react";
import type { StreamStatus } from "../client/terminal-stream.ts";
import { wellWords } from "./words.ts";

/** How long a terminal may take to open before the well says so: a quicker one only flickers. */
const CONNECTING_AFTER_MS = 300;

/** What the well says over the screen of the view it shows, a first connection only once slow. */
export function useWellWords(status: StreamStatus): string | null {
  const isConnecting = status.kind === "connecting";
  const [isSlow, setSlow] = useState(false);
  useEffect(() => {
    if (!isConnecting) return undefined;
    const due = setTimeout(() => setSlow(true), CONNECTING_AFTER_MS);
    return () => clearTimeout(due);
  }, [isConnecting]);
  return isConnecting && !isSlow ? null : wellWords(status);
}
