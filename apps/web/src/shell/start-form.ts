import { createContext, use } from "react";

/** Goes back to the start form, which is out of the way while the person reads what presets say. */
export const StartFormContext = createContext<(() => void) | null>(null);

/** The way back to the start form the person came from; null where they came from none. */
export const useStartForm = (): (() => void) | null => use(StartFormContext);
