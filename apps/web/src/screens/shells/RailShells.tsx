import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { useMemo, useState } from "react";
import { useProjects } from "../../shell/project.tsx";
import { useRecentFolders } from "../../subjects/folders.ts";
import { useHomeFolder } from "../../subjects/projects.ts";
import { SHELLS_SHOWN, useShellActions, useShells } from "../../subjects/shells.ts";
import { useClock, useShown } from "../live.ts";
import { useNewShell } from "./new-shell.ts";
import { type OfferedShell, useOffers } from "./offers.ts";
import { OtherFolder } from "./OtherFolder.tsx";
import { OTHER_ID, otherPlaces, placeOf } from "./places.ts";
import { ShellList } from "./ShellList.tsx";

/** The most the view shows. */
const MOST_SHOWN = 200;

/** How often ages move on, and how often a shell's wait does while one is opening or closing. */
const TICK_MS = 30_000;
const WAIT_TICK_MS = 1_000;

const NONE: readonly OfferedShell[] = [];

/** The rail's shells, live. `now` pins the clock its ages are counted to. */
export function RailShells({ now }: { now?: number }) {
  const [asked, setAsked] = useState(SHELLS_SHOWN);
  const live = useShells(asked);
  const shown = useShown(live);
  const waiting = shown?.shells.some((s) => s.state === "creating" || s.state === "closing");
  const clock = useClock(waiting === true ? WAIT_TICK_MS : TICK_MS, now);
  const { pending, closedAt, onOffer } = useOffers(shown?.shells ?? NONE);
  const actions = useShellActions();
  const { projects } = useProjects();
  const { place, opening, open, openIn } = useNewShell();
  const home = useHomeFolder();
  const used = useRecentFolders();
  const recent = used.status === "loading" ? undefined : used.data;
  const places = useMemo(
    () => otherPlaces(projects, place, recent?.map(({ folder }) => folder) ?? [], home),
    [projects, place, recent, home],
  );
  const [asksFolder, setAsksFolder] = useState(false);
  const pickPlace = (id: string) => {
    if (id === OTHER_ID) setAsksFolder(true);
    const picked = placeOf(id);
    if (picked !== null) openIn(() => picked.place);
  };
  return (
    <>
      {live.status === "error" && (
        <ErrorState message={`Couldn't read the shells: ${live.error.message}`} />
      )}
      {shown === undefined ? (
        live.status === "loading" && <Skeleton label="Loading the shells" />
      ) : (
        <ShellList
          {...shown}
          now={clock}
          place={place}
          places={places}
          opening={opening}
          pending={pending}
          closedAt={closedAt}
          onOffer={onOffer}
          onNew={open}
          onNewAt={pickPlace}
          // Never a row's folder: a list may cut it, which would name another folder.
          onNewBeside={(id) => openIn(async () => (await actions.read(id)).cwd)}
          onShowMore={asked < MOST_SHOWN ? () => setAsked(MOST_SHOWN) : undefined}
        />
      )}
      <OtherFolder isOpen={asksFolder} onOpenChange={setAsksFolder} />
    </>
  );
}
