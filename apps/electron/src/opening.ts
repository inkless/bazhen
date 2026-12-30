import { type Command, type Damage, type Press, type Stage, pressOn } from "./setup-page.ts";
import type { Found, Started } from "./starting.ts";

/** How long the look for a Bazhen may take before the person is told of it. */
const LOOKING_MS = 1_000;
/** What is known where the login shell couldn't be asked: as much as where it gave no answer. */
const UNASKED: Found = { bazhen: null, path: null, isSilent: true };

/** What getting Bazhen to run here needs of the app and of this computer. */
export interface World extends Bazhen {
  /** Shows the page of `stage`. */
  show(stage: Stage): void;
  /** Bazhen answers on `socket`: it is looked for there from now on, and at once. */
  runs(socket: string): void;
  after(ms: number, run: () => void): void;
}

/** A `bazhen` to start Bazhen by. */
export interface Program {
  readonly bazhen: string;
  /** The `PATH` it needs, of the terminals it was found by; null for the app's own. */
  readonly path: string | null;
}

/** What the app can do for a Bazhen on this computer. */
export interface Bazhen {
  /** The `bazhen` of the app's own install, by its whole path; null where there is none. */
  installed(): string | null;
  /** Whether the app brings programs along that it could put here. */
  carries(): boolean;
  /** What is wrong with the version in use of the app's own install; null where nothing is, or none is. */
  damaged(): Promise<Damage | null>;
  /** Asks the login shell for one that somebody else put here. */
  find(): Promise<Found>;
  /** How it is with the command the person may want, whose terminals have the `PATH` `path`. */
  command(path: string | null): Command;
  /**
   * Puts the app's programs here, with that command where `isLinked`, and gives their `bazhen`. It
   * fails with an error that says why, for the person.
   */
  setUp(isLinked: boolean): Promise<string>;
  start(program: Program, says: (said: string) => void): Promise<Started>;
}

/**
 * Gets Bazhen to run where none answers. The app does it by itself once, as it is opened, and from
 * then on only where the person presses for it: people and scripts stop and start Bazhen while the app
 * is open, and one started in between would be in their way.
 */
export function opening(world: World) {
  let stage: Stage = { kind: "none" };
  let isOpened = false;
  /** Whether what is shown stays, though Bazhen may answer by now. */
  let isHeld = false;
  /** Where a Bazhen answers that the person hasn't opened yet. */
  let ready = "";
  /** The look for one that somebody else put here, while it goes on; null as soon as one answers. */
  let looking: object | null = null;
  /** The `PATH` of the person's terminals, once the login shell said it. */
  let path: string | null = null;

  const show = (next: Stage) => {
    stage = next;
    world.show(next);
  };

  /** What is wrong with the app's own install, for an app that brings programs to mend it by. */
  const damage = async () => (world.carries() ? await world.damaged().catch(() => null) : null);

  /** Starts Bazhen by `program`, and once more where that fails, as another start may only be ahead. */
  const start = async (program: Program) => {
    const attempt = (before: string | null) => {
      show({ kind: "starting", said: "", before });
      return world.start(program, (said) => show({ kind: "starting", said, before }));
    };
    const first = await attempt(null);
    const came = first.kind === "failed" ? await attempt(first.why) : first;
    if (came.kind === "failed") {
      const { why } = came;
      const hurt = program.path === null ? await damage() : null;
      isHeld = false;
      if (hurt !== null) {
        show(
          hurt.isNewer
            ? { kind: "damaged-newer", why, version: hurt.version }
            : { kind: "damaged", why },
        );
        return;
      }
      show({
        kind: "failed",
        why,
        found: program.path === null ? null : program.bazhen,
      });
      return;
    }
    if (came.warning !== null) {
      ready = came.socket;
      show({ kind: "warned", warning: came.warning });
      return;
    }
    isHeld = false;
    world.runs(came.socket);
  };
  const setUp = async (isLinked: boolean) => {
    show({ kind: "setting-up" });
    let bazhen: string;
    try {
      bazhen = await world.setUp(isLinked);
    } catch (error) {
      isHeld = false;
      const why = error instanceof Error ? error.message : String(error);
      show({ kind: "not-set-up", why, command: world.command(path), isLinked });
      return;
    }
    await start({ bazhen, path: null });
  };
  /**
   * Starts the Bazhen that somebody else put here, or offers to set one up. One that answers
   * meanwhile is opened, and what the look comes to is then no matter.
   */
  const lookFor = async () => {
    const mine = {};
    looking = mine;
    world.after(LOOKING_MS, () => {
      if (looking === mine) show({ kind: "looking" });
    });
    const found = await world.find().catch(() => UNASKED);
    // With a file missing it isn't even started, and an older one in its place may not open what it kept.
    const hurt = found.bazhen === null ? await damage() : null;
    if (looking !== mine) return;
    looking = null;
    path = found.path;
    if (hurt?.isNewer === true) {
      show({ kind: "damaged-newer", why: "", version: hurt.version });
      return;
    }
    if (found.bazhen === null) {
      const { isSilent } = found;
      show({ kind: "nothing", command: world.command(path), isLinked: true, isSilent });
      return;
    }
    isHeld = true;
    await start({ bazhen: found.bazhen, path });
  };

  /** Runs `work` with what it shows held. */
  const hold = (work: Promise<void>) => {
    work.catch((error: unknown) => {
      isHeld = false;
      show({ kind: "failed", why: String(error), found: null });
    });
  };
  const begin = () => {
    if (looking !== null) return;
    const bazhen = world.installed();
    if (bazhen !== null) {
      isHeld = true;
      hold(start({ bazhen, path: null }));
    } else if (world.carries()) hold(lookFor());
    else show({ kind: "none" });
  };

  const does: Readonly<Record<Press, () => void>> = {
    start: begin,
    "set-up"() {
      isHeld = true;
      hold(setUp(false));
    },
    "set-up-linked"() {
      isHeld = true;
      hold(setUp(true));
    },
    open() {
      isHeld = false;
      world.runs(ready);
    },
  };
  return {
    /** Something answered: whatever comes of it, the app isn't being opened any more. */
    answered() {
      isOpened = true;
      looking = null;
    },
    /** Nothing answers, and no page of Bazhen's is shown. */
    absent() {
      if (looking !== null) return;
      if (!isOpened) {
        isOpened = true;
        begin();
        return;
      }
      show({ kind: world.installed() !== null || world.carries() ? "gone" : "none" });
    },
    /** The person pressed the link that asks for `what`, on the page that is shown. */
    pressed(what: string) {
      const press = pressOn(stage, what);
      if (press !== null) does[press]();
    },
    isHeld: () => isHeld,
    /**
     * The process of what is shown ended. Shows it again where it is held, as only a press or the
     * end of a start goes on from there, and says whether it did.
     */
    showsAgain(): boolean {
      if (isHeld) world.show(stage);
      return isHeld;
    },
  };
}
