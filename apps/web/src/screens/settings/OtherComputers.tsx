import { Button } from "@bazhen/web-ui/Button.tsx";
import type { DesktopComputer, DesktopComputers } from "../../host/desktop-bridge.ts";
import { type ReactNode, type RefObject, useEffect, useRef, useState } from "react";
import type { AppComputers } from "../../host/app-computers.ts";
import { useAppComputers, useHost } from "../../host/hooks.ts";
import {
  type ComputerRow,
  type Computers as Links,
  type TurnedAwayRow,
  useComputerActions,
  useComputers,
} from "../../subjects/computers.ts";
import { TURNED_AWAY, nameOf, notCalled } from "./computer-words.ts";
import { when } from "./words.ts";
import { ComputerMessages } from "./ComputerMessages.tsx";
import { AddComputer, EditComputer, NameComputer } from "./ComputerDialogs.tsx";
import { OrderList, type OrderedRow } from "./OrderList.tsx";
import "./other-computers.css";
import "./parts.css";

/**
 * This computer and the others, each other with its switch for messages. The page of the computer
 * the desktop app runs on has the app's list, to add to and to order; every other page those with
 * messages on.
 */
export function OtherComputers() {
  const { computers } = useHost();
  const shown = useAppComputers();
  const read = useComputers();
  const messages = messagesIn(read);
  if (computers === null || computers === "older") {
    return <Served messages={messages} isOlder={computers === "older"} />;
  }
  if (shown === null || shown.now === null) return null;
  return <Computers app={shown.app} now={shown.now} asked={shown.asked} messages={messages} />;
}

const HEADING = "other-computers-heading";
const NOBODY: Links = {
  name: null,
  host: null,
  mayAct: false,
  calledThere: null,
  computers: [],
  turnedAway: [],
};

/** How messages stand with each other computer. */
interface Messages extends Links {
  /** Whether that is known; until then no computer has a switch. */
  readonly isKnown: boolean;
  /** Why it can't be. */
  readonly failed: string | null;
}

const messagesIn = (read: ReturnType<typeof useComputers>): Messages => ({
  ...((read.status === "loading" ? null : read.data) ?? NOBODY),
  isKnown: read.status === "ready",
  failed: read.status === "error" ? read.error.message : null,
});

const HERE = "This computer";

/** The window that names this computer, and what opens it, or null where the person can't. */
function useNaming({ name, host, mayAct }: Messages) {
  const [{ isOpen, opening }, setOpened] = useState({ isOpen: false, opening: 0 });
  const canName = mayAct && host !== null;
  return {
    onEdit: canName
      ? () => setOpened((last) => ({ isOpen: true, opening: last.opening + 1 }))
      : undefined,
    dialog: canName && (
      <NameComputer
        // The windows of the other computers stand beside it, by keys of their own.
        key={`here-${opening}`}
        name={name}
        host={host}
        isOpen={isOpen}
        onClose={() => setOpened((last) => ({ ...last, isOpen: false }))}
      />
    ),
  };
}

/** This computer and those with messages on, where there is no app to add another in. */
function Served({ messages, isOlder }: { readonly messages: Messages; readonly isOlder: boolean }) {
  const heading = useRef<HTMLHeadingElement>(null);
  const { failed, isKnown, name, host, computers, turnedAway } = messages;
  const naming = useNaming(messages);
  const here = name ?? host;
  if (failed === null && !isKnown && !isOlder) return null;
  return (
    <section className="settings-part" aria-labelledby={HEADING}>
      <h2 ref={heading} id={HEADING} tabIndex={-1}>
        Computers
      </h2>
      <p>
        {isOlder
          ? "This app is older than Bazhen here. Update it, then open it again, to add and manage computers."
          : computers.length > 0
            ? "Agents on these and here can write to each other. Add others in the desktop app."
            : "Add your other computers in the desktop app."}
      </p>
      <Problems messages={messages} />
      {(here !== null || computers.length > 0) && (
        <Rows rows={computers} messages={messages} heading={heading}>
          {here !== null && (
            <li className="project-order-row">
              <div className="project-order-line">
                <span className="project-order-words">
                  <span className="project-order-name">{here}</span>
                  <span className="project-order-folder">{HERE}</span>
                </span>
                {naming.onEdit !== undefined && (
                  <Button size="sm" aria-label={`Edit ${here}`} onPress={naming.onEdit}>
                    Edit
                  </Button>
                )}
              </div>
            </li>
          )}
        </Rows>
      )}
      {turnedAway.length > 0 && <TurnedAway rows={turnedAway} />}
      {naming.dialog}
    </section>
  );
}

function Problems({ messages: { isKnown, failed, mayAct } }: { readonly messages: Messages }) {
  if (failed !== null) {
    return (
      <p role="alert" className="settings-problem">
        Whether agents can write to each other can&apos;t be shown: {failed}
      </p>
    );
  }
  return mayAct || !isKnown ? null : <p>Only a paired device can turn messages on and off.</p>;
}

interface RowsProps {
  readonly rows: readonly ComputerRow[];
  readonly messages: Messages;
  /** Takes the focus from the switch of a row that goes. */
  readonly heading: RefObject<HTMLElement | null>;
  /** What stands before them. */
  readonly children?: ReactNode;
}

/** Computers with messages on that this page's app doesn't have. */
function Rows({ rows, messages, heading, children }: RowsProps) {
  const { computers } = useHost();
  return (
    <ul className="project-order">
      {children}
      {rows.map((row) => {
        const name = nameOf(row);
        return (
          <li key={row.id} className="project-order-row">
            <div className="project-order-line">
              <span className="project-order-words">
                <span className="project-order-name">{name}</span>
                {row.ssh !== null && (
                  <span
                    className="project-order-folder project-order-path"
                    title={`ssh ${row.ssh}`}
                  >
                    ssh {row.ssh}
                  </span>
                )}
                {row.ssh === null && row.host !== null && row.host !== name && (
                  <span className="project-order-folder">{row.host}</span>
                )}
              </span>
            </div>
            <ComputerMessages
              name={name}
              row={row}
              inApp={null}
              mayAct={messages.mayAct}
              calledThere={messages.calledThere}
              isOneWay={computers === null}
              onGone={() => heading.current?.focus()}
            />
          </li>
        );
      })}
    </ul>
  );
}

/** Those that connected by themselves and weren't let in. */
function TurnedAway({ rows }: { readonly rows: readonly TurnedAwayRow[] }) {
  return (
    <>
      <h3>Not let in</h3>
      <ul className="settings-list">
        {rows.map(({ id, name, host, why, at }) => (
          <li key={id} className="settings-entry">
            <p className="settings-said">
              {name === null ? host : `${name}, on ${host}`}, {when(at)}
            </p>
            <p>{TURNED_AWAY[why]}</p>
          </li>
        ))}
      </ul>
    </>
  );
}

/** What the row of this computer goes by, which no other computer's id is. */
const HOME = "home";

/** The window that is open, or was last; `opening` tells one opening from the next. */
interface Opened {
  readonly computer: DesktopComputer | null;
  readonly isOpen: boolean;
  readonly opening: number;
}

interface ComputersProps {
  readonly app: AppComputers;
  readonly now: DesktopComputers;
  readonly asked: ReturnType<AppComputers["asked"]>;
  readonly messages: Messages;
}

function Computers({ app, now, asked, messages }: ComputersProps) {
  const { home, others } = now;
  const heading = useRef<HTMLHeadingElement>(null);
  const [wantsOrder, setWantsOrder] = useState(false);
  const [opened, setOpened] = useState<Opened>({ computer: null, isOpen: false, opening: 0 });
  const [removed, setRemoved] = useState(0);
  // A removed computer's Edit, which would take focus back from its window, goes with it.
  useEffect(() => {
    if (removed > 0) heading.current?.focus();
  }, [removed]);
  /** Opens the window of `computer`, or for a new one, unless one is open with what is typed in it. */
  const open = (computer: DesktopComputer | null) =>
    setOpened((last) =>
      last.isOpen ? last : { computer, isOpen: true, opening: last.opening + 1 },
    );
  const close = () => setOpened((last) => ({ ...last, isOpen: false }));
  const { computer, isOpen, opening } = opened;
  // It may be removed in the app's strip meanwhile.
  if (isOpen && computer !== null && others.every(({ id }) => id !== computer.id)) close();
  /** The last ask of the person's in the app that was seen to here. */
  const [seen, setSeen] = useState<ComputersProps["asked"]>(null);
  if (asked !== null && asked !== seen) {
    setSeen(asked);
    // A newer app may ask for more than this page knows.
    if (asked.what === "add") open(null);
    const wanted = asked.what === "edit" && others.find(({ id }) => id === asked.id);
    if (wanted) open(wanted);
  }
  useEffect(() => {
    if (asked === null) return;
    app.take();
    // The person may have been anywhere, and is to see the list once the window closes.
    heading.current?.scrollIntoView();
  }, [app, asked]);
  const actions = useComputerActions();
  const rowOf = (id: string) => messages.computers.find((row) => row.id === id) ?? null;
  const elsewhere = messages.computers.filter((row) => others.every(({ id }) => id !== row.id));
  /** The computer whose new name wasn't taken for messages, and why. */
  const [misnamed, setMisnamed] = useState<{ readonly id: string; readonly why: string } | null>(
    null,
  );
  if (misnamed !== null && rowOf(misnamed.id) === null) setMisnamed(null);
  /**
   * Has messages that are on with `one` follow what the person changed in it, each by itself. Its row
   * says which ssh they go by where that isn't the app's.
   */
  const follow = (one: DesktopComputer, name: string, ssh: string) => {
    if ((rowOf(one.id)?.ssh ?? null) === null) return;
    if (ssh !== one.destination) actions.change(one.id, { ssh }).catch(() => undefined);
    if (name === one.name) return;
    setMisnamed(null);
    if (name === "") return;
    actions
      .change(one.id, { name })
      .catch((error: unknown) => setMisnamed({ id: one.id, why: notCalled(name, error) }));
  };
  const naming = useNaming(messages);
  const canOrder = others.length > 1;
  const isReordering = wantsOrder && canOrder;
  const rows: readonly OrderedRow[] = [
    {
      id: HOME,
      name: messages.name ?? messages.host ?? home.name,
      says: <span className="project-order-folder">{HERE}</span>,
      onEdit: naming.onEdit,
    },
    ...others.map((one) => ({
      id: one.id,
      name: one.name,
      says: (
        <span className="project-order-folder" title={`ssh ${one.destination}`}>
          {one.isAway && <span className="other-computers-away">Can&apos;t be reached now</span>}
          <span className="project-order-path">ssh {one.destination}</span>
        </span>
      ),
      below: messages.isKnown && (
        <ComputerMessages
          name={one.name}
          row={rowOf(one.id)}
          inApp={one}
          misnamed={misnamed?.id === one.id ? misnamed.why : null}
          mayAct={messages.mayAct}
          calledThere={messages.calledThere}
        />
      ),
      onEdit: () => open(one),
    })),
  ];
  const dialog = { app, isOpen, onClose: close };
  return (
    <section className="settings-part" aria-labelledby={HEADING}>
      <div className="project-order-head">
        <h2 ref={heading} id={HEADING} tabIndex={-1}>
          Computers
        </h2>
        <span className="project-order-ways">
          {/* One button, so focus stays on it as it turns into the other. */}
          {canOrder && (
            <Button
              variant={isReordering ? "secondary" : "quiet"}
              onPress={() => setWantsOrder(!isReordering)}
            >
              {isReordering ? "Done" : "Reorder"}
            </Button>
          )}
          {!isReordering && <Button onPress={() => open(null)}>Add a computer</Button>}
        </span>
      </div>
      <p>
        Open the Bazhen of your other computers in this app, over your own <code>ssh</code>. Agents
        write to each other only where you turn it on.
      </p>
      <Problems messages={messages} />
      <OrderList
        rows={rows}
        fixed={1}
        isReordering={isReordering}
        onMove={(id, to) => void app.move(id, to - 1)}
      />
      {elsewhere.length > 0 && (
        <>
          <h3>Not in this app</h3>
          <Rows rows={elsewhere} messages={messages} heading={heading} />
        </>
      )}
      {messages.turnedAway.length > 0 && <TurnedAway rows={messages.turnedAway} />}
      {naming.dialog}
      {computer === null ? (
        <AddComputer key={opening} {...dialog} />
      ) : (
        <EditComputer
          key={opening}
          {...dialog}
          computer={computer}
          hasMessages={(rowOf(computer.id)?.ssh ?? null) !== null}
          onEdited={(name, destination) => follow(computer, name, destination)}
          onRemoved={() => {
            close();
            setRemoved((count) => count + 1);
          }}
        />
      )}
    </section>
  );
}
