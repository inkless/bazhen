import { createContext } from "react";

/**
 * Opens the dialog that starts an agent over the screen that asks, which stays as it is, with what
 * was typed in it, once the agent has started. Null where nothing starts one.
 */
export const StartAgentContext = createContext<(() => void) | null>(null);
