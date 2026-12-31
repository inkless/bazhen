import { SkillResponse, SkillsResponse } from "@bazhen/protocol/web";
import { useAnswer } from "../store/answer.ts";

type OnShown = (listener: () => void) => () => void;

/** The person's skills, which agents get; their files may change at any time. */
export const useSkills = (onShown: OnShown) => useAnswer("/v1/skills", SkillsResponse, onShown);

/** The skill `name`, whole. */
export const useSkill = (name: string, onShown: OnShown) =>
  useAnswer(`/v1/skills/${encodeURIComponent(name)}`, SkillResponse, onShown);
