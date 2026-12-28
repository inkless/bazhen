import { useRef, useState } from "react";
import { useProjects } from "../../shell/project.tsx";
import { navigateFromHere } from "../../shell/router.tsx";
import { typeForShell } from "../../shell/terminal-focus.ts";
import { useToast } from "../../shell/toasts.tsx";
import { useShellActions } from "../../subjects/shells.ts";
import { useLastRoom } from "../../terminal/last-room.ts";
import { failureOf } from "../needs-you/NeedRowView.tsx";
import type { Place } from "./places.ts";

/** What a press that opens a shell begins: what is typed from then on, and the way there. */
function begin() {
  const typed = typeForShell();
  return { typed, go: navigateFromHere(typed) };
}

/**
 * Opens standalone shells, one at a time, and goes to each. `place` is where one opens unless
 * another place is asked for: the folder of the current project, or of the open agent's while all
 * are shown, or home. A refusal is said in a toast.
 */
export function useNewShell() {
  const { startsIn } = useProjects();
  const actions = useShellActions();
  const lastRoom = useLastRoom();
  const toast = useToast();
  const flying = useRef<ReturnType<typeof begin>>(null);
  const [opening, setOpening] = useState(false);
  const place: Place = startsIn?.folder || undefined;
  const openIn = (find: () => Place | Promise<Place>) => {
    const isFlying = flying.current !== null;
    // Pressed again, it is the same shell still, which has what is typed from now on.
    flying.current = begin();
    if (isFlying) return;
    setOpening(true);
    const open = async () => {
      const cwd = await find();
      return actions.open(actions.newKey(), {
        ...(cwd === undefined ? {} : { cwd }),
        ...lastRoom(),
      });
    };
    open()
      .then(
        (id) => flying.current?.go({ name: "shell", id }),
        (error: unknown) => {
          flying.current?.typed.stop();
          toast.show("No new shell was opened.", { detail: failureOf(error), failure: true });
        },
      )
      .finally(() => {
        flying.current = null;
        setOpening(false);
      });
  };
  return { place, opening, open: () => openIn(() => place), openIn };
}
