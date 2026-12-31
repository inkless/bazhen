import type { HarnessDefaults, HarnessId, ListedLauncher } from "@bazhen/protocol/web";
import type { ReadLaunchers } from "../../subjects/launchers.ts";
import type { ModelLists, OfferedModels } from "../../subjects/models.ts";
import { harnessName } from "../agent/agent.ts";

/** What an agent is started with: a harness by itself, or through a launcher of the person's. */
export interface StartWith {
  /** Tells a launcher from a harness, whatever its name. */
  readonly id: string;
  readonly name: string;
  readonly harness: HarnessId;
  readonly launcher: ListedLauncher | null;
  /** What config.toml says of it: the launcher's own entry, or the harness's; null when nothing. */
  readonly own: Pick<HarnessDefaults, "model" | "effort" | "models"> | null;
  /** Why it can't be used; null when it can. */
  readonly problem: string | null;
}

const alone = (harness: HarnessId): StartWith => ({
  id: harness,
  name: harnessName(harness),
  harness,
  launcher: null,
  own: null,
  problem: null,
});

/** What a form starts with until the person picks another. */
export const CLAUDE_CODE = alone("claude-code");

export const HARNESSES: readonly StartWith[] = [CLAUDE_CODE, alone("codex"), alone("opencode")];

/** The harnesses with what config.toml says of each, then each launcher read, those that can't be used among them. */
export function startsWith(read: ReadLaunchers): readonly StartWith[] {
  if (read.status !== "ready") return HARNESSES;
  const launchers = read.launchers.map((launcher) => ({
    id: `launcher ${launcher.name}`,
    name: launcher.name,
    // One whose entry can't be read says none, and can't be picked either.
    harness: launcher.harness ?? CLAUDE_CODE.harness,
    launcher,
    own: launcher,
    problem: launcher.problem,
  }));
  const harnesses = HARNESSES.map((one) => ({
    ...one,
    own: read.harnesses.find(({ harness }) => harness === one.harness) ?? null,
  }));
  return [...harnesses, ...launchers];
}

/**
 * `picked` as `read` has it now. A launcher that has gone since isn't exchanged for the harness
 * alone, which would start something the person didn't pick.
 */
export const currentOf = (picked: StartWith, read: ReadLaunchers): StartWith =>
  startsWith(read).find(({ id }) => id === picked.id) ?? {
    ...picked,
    problem:
      read.status === "ready"
        ? "config.toml no longer names it"
        : "the launchers haven't been read again",
  };

/**
 * What config.toml says a new session starts on, through a launcher or by a harness itself, with the effort unless another is
 * picked; null where it says nothing.
 */
export function ownDefault({ name, own }: StartWith, isEffortPicked = false): string | null {
  if (own?.model === undefined && own?.effort === undefined) return null;
  const { model = `the model that ${name} picks`, effort } = own;
  return effort === undefined || isEffortPicked ? model : `${model} at ${effort} effort`;
}

/**
 * The effort config.toml says a new session starts at on `model`, null for Default; null where it
 * says none. It is chosen for config.toml's own model, so another goes without, as the daemon has it.
 */
export const ownEffort = ({ own }: StartWith, model: string | null): string | null =>
  model === null || model === own?.model ? (own?.effort ?? null) : null;

/**
 * The models `one` offers: a launcher's are those its entry names, and a harness is asked, those
 * config.toml names for it after its own.
 */
export function modelsOf({ harness, launcher, own }: StartWith, lists: ModelLists): OfferedModels {
  const named = (own?.models ?? []).map((id) => ({ id, name: id, description: null }));
  if (launcher !== null) return { status: "ready", models: named };
  const found = lists.of(harness);
  if (found.status !== "ready") return found;
  const more = named.filter(({ id }) => !found.models.some((one) => one.id === id));
  return { ...found, models: [...found.models, ...more] };
}
