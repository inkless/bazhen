import { createContext, use } from "react";
import type { StreamEnv } from "../client/terminal-stream.ts";

/** What the page's terminals open their streams with, or a story's or a test's fake of it. */
export const StreamsContext = createContext<StreamEnv | null>(null);

/** Whether a close of the page asks first while Ctrl is down in a terminal, as `offersInstall` says. */
export const GuardsCloseContext = createContext(false);

export function useStreams(): StreamEnv {
  const env = use(StreamsContext);
  if (env === null) throw new Error("a terminal was used outside a StreamsContext");
  return env;
}
