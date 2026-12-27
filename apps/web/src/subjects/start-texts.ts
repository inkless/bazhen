import { AgentToldResponse, StartTextsResponse } from "@bazhen/protocol/web";
import { useEffect, useRef } from "react";
import { type Answer, useAnswer } from "../store/answer.ts";

export type { Answer };

type OnShown = (listener: () => void) => () => void;

/** What an agent started now would be told; the files behind it may change at any time. */
export const useStartTexts = (onShown: OnShown) =>
  useAnswer("/v1/presets/texts", StartTextsResponse, onShown);

/** The text the agent `id` was given at its launch, read again once it is launched again. */
export function useAgentTold(id: string, onShown: OnShown, generation: number | null) {
  const path = `/v1/agents/${encodeURIComponent(id)}/told`;
  const { read, readAgain } = useAnswer(path, AgentToldResponse, onShown);
  const seen = useRef(generation);
  useEffect(() => {
    const was = seen.current;
    seen.current = generation;
    if (was !== null && was !== generation) readAgain();
  }, [generation, readAgain]);
  return { read, readAgain };
}
