/**
 * What Playwright needs between its time limit and the CI step's: stopping the test it was
 * running, the global teardown closing the daemons' holders, and writing the report the job
 * uploads. A run that is cut off by the step instead leaves no report.
 */
export const TEARDOWN_MS = 90_000;

/** The least the tests may be left: under it, the builds took the run's time. */
export const LEAST_MS = 60_000;

/**
 * Playwright's `globalTimeout` for a run that must end by `deadline`, in seconds since the epoch,
 * at `now`, in milliseconds: what is left less the teardown's reserve. 0, which Playwright takes for
 * no limit, when nothing set a deadline.
 */
export function timeLimit(deadline: number | undefined, now: number): number {
  if (deadline === undefined) return 0;
  const left = deadline * 1000 - now - TEARDOWN_MS;
  if (left < LEAST_MS) {
    throw new Error(
      `the deadline, ${new Date(deadline * 1000).toISOString()}, leaves the tests ` +
        `${String(Math.round(left / 1000))} s once ${String(TEARDOWN_MS / 1000)} s is kept for ` +
        "teardown: the builds before them took the run's time",
    );
  }
  return left;
}

/** What the environment says of the run's time limit. */
export interface TimeLimitSettings {
  /** The limit an earlier evaluation of the config chose, in milliseconds. */
  chosen: string | undefined;
  /** The deadline whatever started the run set, in seconds since the epoch. */
  deadline: string | undefined;
  /** Whether the run is a GitHub Actions job, whose step must set a deadline. */
  onActions: boolean;
}

const DIGITS = /^\d+$/;

/**
 * The run's time limit at `now`: the one an earlier evaluation chose, or else the one `deadline`
 * leaves. A run on GitHub Actions with no deadline is refused rather than left with no limit: the
 * step that starts it sets one. Elsewhere, as in test-real, no deadline is no limit.
 */
export function runTimeLimit(settings: TimeLimitSettings, now: number): number {
  const { chosen, deadline, onActions } = settings;
  if (chosen !== undefined) {
    if (!DIGITS.test(chosen)) {
      throw new Error(`BZ_E2E_TIME_LIMIT is ${chosen}, not a number of milliseconds`);
    }
    if (onActions && Number(chosen) === 0) {
      throw new Error(
        `BZ_E2E_TIME_LIMIT is ${chosen}, no limit, which a run on GitHub Actions may not have`,
      );
    }
    return Number(chosen);
  }
  if (deadline === undefined) {
    if (onActions) {
      throw new Error("BZ_E2E_DEADLINE is unset: on GitHub Actions the step sets it");
    }
    return timeLimit(undefined, now);
  }
  if (!DIGITS.test(deadline)) {
    throw new Error(`BZ_E2E_DEADLINE is ${deadline}, not seconds since the epoch`);
  }
  return timeLimit(Number(deadline), now);
}
