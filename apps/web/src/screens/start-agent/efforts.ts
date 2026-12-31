import { useState } from "react";
import type { HarnessModel } from "@bazhen/protocol/web";
import type { ModelLists, OfferedModels } from "../../subjects/models.ts";
import type { StartWith } from "./start-with.ts";

/** What a start is to be on, as far as it is picked. */
interface Start {
  readonly startWith: StartWith;
  /** The id of the model picked; null for Default. */
  readonly model: string | null;
  /** Whether it goes on from a past conversation, whose model config.toml's doesn't replace. */
  readonly isContinued: boolean;
}

/** The efforts a start may be given, in the harness's own words and order. */
export interface OfferedEfforts {
  readonly efforts: readonly string[];
  /** Whether some model has others, which a start on one not known can't be sure of. */
  readonly hasMore: boolean;
}

const NONE: OfferedEfforts = { efforts: [], hasMore: false };

/** The model a start is known to be on: the one picked, or else config.toml's. */
const startsOn = ({ startWith, model, isContinued }: Start): string | undefined =>
  model ?? (isContinued ? undefined : startWith.own?.model);

/** The efforts that each of `models` that takes any has. */
function sharedBy(models: readonly HarnessModel[]): OfferedEfforts {
  const each = models.flatMap(({ efforts = [] }) => (efforts.length === 0 ? [] : [efforts]));
  const efforts = (each[0] ?? []).filter((one) => each.every((all) => all.includes(one)));
  return { efforts, hasMore: each.some((all) => all.length > efforts.length) };
}

/**
 * What `start` may be given, by the models its harness or its other computer `found` itself; null
 * while they aren't known. Where it isn't known which model that will be, only what all of them
 * share is sure to be one of its own: a harness doesn't say that it lacks one.
 */
export function effortsOf(start: Start, found: OfferedModels): OfferedEfforts | null {
  const { harness, launcher } = start.startWith;
  // The models of a launcher here are its own, and nothing says what they take.
  if (launcher !== null && !launcher.remote) return NONE;
  const id = startsOn(start);
  // opencode takes an effort only with a model, on another computer too.
  if (harness === "opencode" && id === undefined) return NONE;
  if (found.status !== "ready") return null;
  const model = found.models.find((one) => one.id === id);
  if (model !== undefined) return { efforts: model.efforts ?? [], hasMore: false };
  // Another computer starts on no model it doesn't list.
  return launcher === null ? sharedBy(found.models) : NONE;
}

/**
 * The effort `picked`, and none where it is known not to be offered. While that isn't known, as with
 * a list read again, it is asked for: the daemon refuses one that doesn't fit, and says why.
 */
export const usedOf = (picked: string | null, offered: OfferedEfforts | null): string | null =>
  picked === null || offered === null || offered.efforts.includes(picked) ? picked : null;

/**
 * Says that the effort `picked` is dropped, as what `start` is on lacks it; null where nothing is,
 * or that isn't known. `label` is what the form calls the model picked.
 */
export function droppedEffort(
  picked: string | null,
  offered: OfferedEfforts | null,
  start: Start,
  label: string | null,
): string | null {
  if (picked === null || offered === null || offered.efforts.includes(picked)) return null;
  const model = label ?? startsOn(start);
  if (model === undefined) {
    return `Not every model of ${start.startWith.name} has the effort “${picked}”, so the effort is Default.`;
  }
  return offered.efforts.length === 0
    ? `${model} takes no effort, so “${picked}” isn't used.`
    : `${model} has no effort “${picked}”, so the effort is Default.`;
}

/** What is picked for the effort of a start here, and what comes of it. */
export interface EffortChoice {
  /** What there is to pick; null while that isn't known. */
  readonly offered: OfferedEfforts | null;
  /** What the start asks for; null to name none. */
  readonly effort: string | null;
  /** Says that what was picked isn't used, and why; null while it is. */
  readonly dropped: string | null;
  readonly pick: (effort: string | null) => void;
}

/** The effort of a start on this computer. One picked is kept, for when a model that has it is back. */
export function useEffortChoice(
  start: Start,
  models: ModelLists,
  label: string | null,
): EffortChoice {
  const { startWith } = start;
  const [picked, setPicked] = useState<{ of: StartWith; effort: string } | null>(null);
  const isOwn = picked?.of.id === startWith.id;
  const offered = effortsOf(start, models.of(startWith.harness));
  const own = isOwn ? picked.effort : null;
  return {
    offered,
    effort: usedOf(own, offered),
    // Each harness has words of its own, so one picked holds for its own alone, as a model does.
    dropped:
      picked === null || isOwn
        ? droppedEffort(own, offered, start, label)
        : `“${picked.effort}” is ${picked.of.name}'s, so the effort is Default.`,
    pick: (effort) => setPicked(effort === null ? null : { of: startWith, effort }),
  };
}
