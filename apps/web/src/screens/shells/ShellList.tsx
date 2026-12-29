import { Button } from "@bazhen/web-ui/Button.tsx";
import { Icon } from "@bazhen/web-ui/Icon.tsx";
import { Lamp } from "@bazhen/web-ui/Lamp.tsx";
import { Menu, type MenuEntry } from "@bazhen/web-ui/Menu.tsx";
import { memo, useId, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useRevealedLines } from "../../shell/reveal.ts";
import { RouteLink, usePath } from "../../shell/router.tsx";
import { since } from "../fleet/line.ts";
import { type ShellFolderRow, type ShellLineRow, standaloneGroups } from "./folders.ts";
import { useHeldGroups } from "./hold.ts";
import { NewShellButton } from "./NewShellButton.tsx";
import type { Place } from "./places.ts";
import { OFFER_LABELS, type ShellOffer, shellStanding } from "./standing.ts";
import "./shells.css";

export type ShellLineProps = {
  shell: ShellLineRow;
  /** The clock its age and its waits are counted to. */
  now: number;
  /** When this page sent its close, if it did. */
  closedAt?: number | undefined;
  /** An action on it is on its way, so another can't be sent. */
  pending?: boolean;
  onOffer: (id: string, offer: ShellOffer) => void;
};

/** One shell in the rail: a link to it and, when it can't be used, why and what can be done. */
export const ShellLine = memo(function ShellLine({
  shell,
  now,
  closedAt,
  pending = false,
  onOffer,
}: ShellLineProps) {
  const id = useId();
  const { lamp, word, notice, offers } = shellStanding(shell, now, closedAt);
  return (
    <>
      <div className="shell-line picks">
        <Lamp state={lamp} />
        <span className="shell-line-words">
          <RouteLink
            to={{ name: "shell", id: shell.id }}
            className="shell-line-open"
            label={`${shell.label}, ${word}`}
          >
            <span id={id}>{shell.label}</span>
          </RouteLink>
          {shell.openedAt !== null && (
            <span className="shell-line-age">{since(shell.openedAt, now)}</span>
          )}
        </span>
      </div>
      {notice !== null && (
        <div className="shell-line-notice" role="group" aria-labelledby={id}>
          <p>{notice}</p>
          {offers.map((offer) => (
            <Button
              key={offer}
              size="sm"
              variant={offer === "dismiss" ? "quiet" : "secondary"}
              isDisabled={pending}
              onPress={() => onOffer(shell.id, offer)}
            >
              {OFFER_LABELS[offer]}
            </Button>
          ))}
        </div>
      )}
    </>
  );
});

export type ShellListProps = {
  folders: readonly ShellFolderRow[];
  /** The shells the view shows, agents' among them. */
  shells: readonly ShellLineRow[];
  /** How many shells are open in all, shown or not; null when that can't be read. */
  shellCount: number | null;
  now: number;
  /** When this page sent each shell's close. */
  closedAt?: ReadonlyMap<string, number>;
  /** The shells with an action on its way. */
  pending?: ReadonlySet<string>;
  /** Where New shell opens one. */
  place: Place;
  /** The menu of where else one can open. */
  places: readonly MenuEntry[];
  /** A new shell is on its way. */
  opening?: boolean;
  onOffer: ShellLineProps["onOffer"];
  onNew: () => void;
  /** Opens one at the item of `places` with this id. */
  onNewAt: (id: string) => void;
  /** Opens one more in the folder of the shell with this id. */
  onNewBeside: (id: string) => void;
  /** Left out when no more can be shown. */
  onShowMore?: (() => void) | undefined;
};

/** The rail's standalone shells, by the folder each was opened in. */
export function ShellList({
  folders,
  shells,
  shellCount,
  now,
  closedAt,
  pending,
  place,
  places,
  opening = false,
  onOffer,
  onNew,
  onNewAt,
  onNewBeside,
  onShowMore,
}: ShellListProps) {
  const id = useId();
  const box = useRevealedLines();
  // Drawn again on a move, for the newly selected line to be brought into view.
  usePath();
  const open = useMemo(() => standaloneGroups(folders, shells), [folders, shells]);
  const count = open.reduce((sum, group) => sum + group.shells.length, 0);
  const more = shellCount === null || shells.length < shellCount;
  const { groups, passNext } = useHeldGroups(open, !more);
  const offer: ShellListProps["onOffer"] = (shellId, what) => {
    passNext();
    onOffer(shellId, what);
  };
  const latest = useRef(offer);
  useLayoutEffect(() => {
    latest.current = offer;
  });
  // One function across draws, as a new one draws every line again.
  const [offered] = useState(
    () =>
      (...asked: Parameters<typeof offer>) =>
        latest.current(...asked),
  );
  return (
    <section className="shell-list" aria-labelledby={id}>
      <header className="shell-list-head">
        <h2 id={id}>Shells</h2>
        <span className="shell-list-count">{`${count} standalone${more ? " shown" : ""}`}</span>
        <div className="shell-list-new">
          <NewShellButton
            size="sm"
            place={place}
            opening={opening}
            onPress={() => {
              passNext();
              onNew();
            }}
          />
          <Menu
            placement="bottom end"
            trigger={
              <Button size="sm" aria-label="Open a shell in another folder">
                <Icon name="chevron-down" size="sm" />
              </Button>
            }
            items={places}
            onAction={(item) => {
              passNext();
              onNewAt(item);
            }}
          />
        </div>
      </header>
      <div className="shell-list-body" {...box}>
        {groups.map((group) => (
          <section key={group.id} aria-labelledby={`${id}-${group.id}`}>
            <div className="shell-list-folder">
              <h3 id={`${id}-${group.id}`}>{group.path}</h3>
              <Button
                size="sm"
                variant="quiet"
                aria-label={`Open another shell in ${group.path}`}
                onPress={() => {
                  const beside = group.shells.find(({ state }) => state !== "closed");
                  passNext();
                  onNewBeside((beside ?? group.shells[0])?.id ?? "");
                }}
              >
                <Icon name="plus" size="sm" />
              </Button>
            </div>
            <ul>
              {group.shells.map((shell) => (
                <li key={shell.id}>
                  <ShellLine
                    shell={shell}
                    now={now}
                    closedAt={closedAt?.get(shell.id)}
                    pending={pending?.has(shell.id) ?? false}
                    onOffer={offered}
                  />
                </li>
              ))}
            </ul>
          </section>
        ))}
        {more && (
          <div className="shell-list-more">
            <p>
              {shellCount === null
                ? "More shells may be open: how many are can't be read."
                : `From the newest ${shells.length} of ${shellCount} open shells, agents' included.`}
            </p>
            {onShowMore !== undefined && (
              <Button size="sm" onPress={onShowMore}>
                Show more
              </Button>
            )}
          </div>
        )}
      </div>
    </section>
  );
}
