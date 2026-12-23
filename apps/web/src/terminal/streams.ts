import { createContext, use } from "react";
import type { StreamEnv } from "../client/terminal-stream.ts";
import { BUILT_IN } from "./settings.ts";

/** What the page's terminals open their streams with, or a story's or a test's fake of it. */
export const StreamsContext = createContext<StreamEnv | null>(null);

/** Whether a close of the page asks first while Ctrl is down in a terminal, as `offersInstall` says. */
export const GuardsCloseContext = createContext(false);

/** How this device's terminals are drawn and typed in; the built-in way outside the app. */
export const SettingsContext = createContext(BUILT_IN);

export function useStreams(): StreamEnv {
  const env = use(StreamsContext);
  if (env === null) throw new Error("a terminal was used outside a StreamsContext");
  return env;
}
