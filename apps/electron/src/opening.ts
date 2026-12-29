import type { Name } from "./programs.ts";
import { type Press, type Stage, pressOn } from "./setup-page.ts";
import type { Started } from "./starting.ts";

/** What getting Bazhen to run here needs of the app and of this computer. */
export interface World extends Bazhen {
  /** Shows the page of `stage`. */
  show(stage: Stage): void;
  /** Bazhen answers on `socket`: it is looked for there from now on, and at once. */
  runs(socket: string): void;
}

/** What the app can do for a Bazhen on this computer. */
export interface Bazhen {
  /** The `bazhen` of the app's own install, by its whole path; null where there is none. */
  installed(): string | null;
  /** Whether the app brings programs along that it could put here. */
  carries(): boolean;
  /** What has the name of the command the person may want. */
  name(): Name;
  /** Puts the app's programs here, with that command where `isLinked`, and gives their `bazhen`. */
  setUp(isLinked: boolean): Promise<string>;
  /** Why that failed, for the person. */
  whyNot(error: unknown): string;
  start(bazhen: string, says: (said: string) => void): Promise<Started>;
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

  const show = (next: Stage) => {
    stage = next;
    world.show(next);
  };

  /** Starts Bazhen by `bazhen`, and once more where that fails, as another start may only be ahead. */
  const start = async (bazhen: string) => {
    const attempt = (before: string | null) => {
      show({ kind: "starting", said: "", before });
      return world.start(bazhen, (said) => show({ kind: "starting", said, before }));
    };
    const first = await attempt(null);
    const came = first.kind === "failed" ? await attempt(first.why) : first;
    if (came.kind === "failed") {
      isHeld = false;
      show({ kind: "failed", why: came.why });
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
      show({ kind: "not-set-up", why: world.whyNot(error), name: world.name(), isLinked });
      return;
    }
    await start(bazhen);
  };

  /** Runs `work` with what it shows held. */
  const hold = (work: Promise<void>) => {
    work.catch((error: unknown) => {
      isHeld = false;
      show({ kind: "failed", why: String(error) });
    });
  };
  const begin = () => {
    const bazhen = world.installed();
    if (bazhen !== null) {
      isHeld = true;
      hold(start(bazhen));
    } else if (world.carries()) show({ kind: "nothing", name: world.name(), isLinked: true });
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
    },
    /** Nothing answers, and no page of Bazhen's is shown. */
    absent() {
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
