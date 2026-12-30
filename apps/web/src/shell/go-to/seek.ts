import { createContext } from "react";

/** Searches the whole Notebook for some words, for its page to show once it is opened. */
export const SeekContext = createContext<(find: string) => void>(() => undefined);
