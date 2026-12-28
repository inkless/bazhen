import { useRef, useState } from "react";
import { useProjects } from "../../shell/project.tsx";
import { navigateFromHere } from "../../shell/router.tsx";
import { useToast } from "../../shell/toasts.tsx";
import { useShellActions } from "../../subjects/shells.ts";
import { useLastRoom } from "../../terminal/last-room.ts";
import { failureOf } from "../needs-you/NeedRowView.tsx";
import type { Place } from "./places.ts";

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
  const flying = useRef(false);
  const [opening, setOpening] = useState(false);
  const place: Place = startsIn?.folder || undefined;
  const openIn = (find: () => Place | Promise<Place>) => {
    if (flying.current) return;
    flying.current = true;
    setOpening(true);
    const go = navigateFromHere();
    const open = async () => {
      const cwd = await find();
      return actions.open(actions.newKey(), {
        ...(cwd === undefined ? {} : { cwd }),
        ...lastRoom(),
      });
    };
    open()
      .then(
        (id) => go({ name: "shell", id }),
        (error: unknown) =>
          toast.show("No new shell was opened.", { detail: failureOf(error), failure: true }),
      )
      .finally(() => {
        flying.current = false;
        setOpening(false);
      });
  };
  return { place, opening, open: () => openIn(() => place), openIn };
}
