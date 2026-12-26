import { createContext, use } from "react";
import type { StreamEnv } from "../client/terminal-stream.ts";
import type { UploadImage } from "./image-paste.ts";
import { DEFAULT_KEY_MAP, type KeyMap, NO_CHANGES } from "./keymap.ts";
import { BUILT_IN } from "./settings.ts";

/** What the page's terminals open their streams with, or a story's or a test's fake of it. */
export const StreamsContext = createContext<StreamEnv | null>(null);

/** Whether a close of the page asks first while Ctrl is down in a terminal, as `offersInstall` says. */
export const GuardsCloseContext = createContext(false);

/** How this device's terminals are drawn; the built-in way outside the app. */
export const SettingsContext = createContext(BUILT_IN);

/** The keys this device stored for its terminals, over everyone's. */
export const DeviceKeysContext = createContext(NO_CHANGES);

/** What a terminal's keys send now, which config.toml can change while terminals are open. */
export const KeyMapContext = createContext<KeyMap>(DEFAULT_KEY_MAP);

/** Copies a text to the device's clipboard; null where the page has none. */
export const CopyContext = createContext<((text: string) => Promise<void>) | null>(null);

/** Has the daemon keep an image pasted in a terminal; null where nothing keeps one. */
export const UploadImageContext = createContext<UploadImage | null>(null);

export function useStreams(): StreamEnv {
  const env = use(StreamsContext);
  if (env === null) throw new Error("a terminal was used outside a StreamsContext");
  return env;
}
