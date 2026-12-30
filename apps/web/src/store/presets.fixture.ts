import { AgentColor, type PresetDefinition, type PresetsResponse } from "@bazhen/protocol/web";

/** The preset of `key`, titled by it and listed by nothing, or what `over` makes of it. */
export const presetDefinition = (
  key: string,
  over: Partial<PresetDefinition> = {},
): PresetDefinition => ({
  key,
  title: key.charAt(0).toUpperCase() + key.slice(1),
  description: `What a ${key} does.`,
  priority: 0,
  icon: null,
  color: null,
  notesFolder: null,
  prompt: "Work.",
  source: "builtin",
  ...over,
});

/** The lead as it ships: first in a list, with a purple flag. */
export const LEAD = presetDefinition("lead", {
  priority: 100,
  icon: "flag",
  color: AgentColor.enum.purple,
});

/** What the daemon answers the read of `presets` with, over a folder with none of the person's files. */
export const presetsAnswer = (
  presets: readonly PresetDefinition[],
  over: Partial<PresetsResponse> = {},
) => ({
  presets,
  problems: [],
  notices: [],
  folder: "/home/ada/.config/bazhen",
  files: [],
  ...over,
});
