import { z } from "zod";

/**
 * A preset's key: the name of its definition's file, and what an assignment or a launch names it
 * by. Which keys are defined is the daemon's to check, against the preset files it has read.
 * An older client knows only `coordinator | lead | worker`, and refuses a snapshot or event
 * naming any other preset, `reviewer` included.
 */
export const Preset = z.string().regex(/^[a-z][a-z0-9-]{0,31}$/, {
  message: "a preset is 1 to 32 lowercase letters, digits or -, starting with a letter",
});
export type Preset = z.infer<typeof Preset>;

/** The presets Bazhen ships a definition of. A user's file may replace any, but none goes away. */
export const BUILTIN_PRESETS = ["lead", "worker", "reviewer"] as const;

export const PresetSource = z.enum(["builtin", "user"]);
export type PresetSource = z.infer<typeof PresetSource>;

export const AgentIcon = z.enum([
  "flag",
  "hammer",
  "eye",
  "compass",
  "flask",
  "bug",
  "book",
  "pen",
  "shield",
  "star",
]);
export type AgentIcon = z.infer<typeof AgentIcon>;

export const AgentColor = z.enum(["purple", "pink", "cyan"]);
export type AgentColor = z.infer<typeof AgentColor>;

/**
 * A preset as its file defines it (foundation-design §11.4): how it is listed, and the prompt an agent
 * launched in it starts with.
 */
export const PresetDefinition = z.object({
  key: Preset,
  title: z.string(),
  description: z.string(),
  /** Where a client lists the preset's agents among the others: the higher, the nearer the top. */
  priority: z.int().default(0),
  /** An `AgentIcon`; null for none. Draw none for a name not known. */
  icon: z.string().nullable().default(null),
  /** The icon's `AgentColor`; null for the text's own. Draw it in that for a name not known. */
  color: z.string().nullable().default(null),
  /**
   * The folder its agents keep notes of their own in, below their project's in the notebook, with
   * `{{name}}` for the name an agent was launched with; null for none.
   */
  notesFolder: z.string().nullable().default(null),
  prompt: z.string(),
  source: PresetSource,
});
export type PresetDefinition = z.infer<typeof PresetDefinition>;

/** A preset or prompt file that was skipped, or taken with a notice, and why. */
export const PresetProblem = z.object({ file: z.string(), problem: z.string() });
export type PresetProblem = z.infer<typeof PresetProblem>;

/** `GET /v1/presets`. */
export const PresetsResponse = z.object({
  presets: z.array(PresetDefinition),
  problems: z.array(PresetProblem),
  notices: z.array(PresetProblem),
});
export type PresetsResponse = z.infer<typeof PresetsResponse>;
