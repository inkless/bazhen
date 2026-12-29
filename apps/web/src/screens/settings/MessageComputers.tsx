import { Button } from "@bazhen/web-ui/Button.tsx";
import { ConfirmDialog } from "@bazhen/web-ui/ConfirmDialog.tsx";
import { type RefObject, useRef, useState } from "react";
import { useHost } from "../../host/hooks.ts";
import {
  type ComputerRow,
  type Computers,
  type TurnedAwayRow,
  useComputerActions,
  useComputers,
} from "../../subjects/computers.ts";
import {
  TURNED_AWAY,
  givenUp,
  nameOf,
  notDone,
  saysItIs,
  standingOf,
  triesOf,
  waitingOf,
} from "./computer-words.ts";
import { when } from "./program-words.ts";
import "./programs.css";

const NONE: Computers = {
  problem: null,
  mayAct: false,
  calledThere: null,
  computers: [],
  turnedAway: [],
};

/**
 * The other computers whose agents exchange messages with those here, drawn once config.toml names
 * one or one connected by itself.
 */
export function MessageComputers() {
  const read = useComputers();
  const isDesktop = useHost().platform.host === "desktop";
  const heading = useRef<HTMLHeadingElement>(null);
  if (read.status === "loading") return null;
  const { problem, mayAct, calledThere, computers, turnedAway } = read.data ?? NONE;
  const failed = read.status === "error" ? read.error.message : null;
  const isEmpty = computers.length === 0 && turnedAway.length === 0;
  if (failed === null && problem === null && isEmpty) return null;
  return (
    <section className="programs" aria-labelledby="message-computers-heading">
      <h2 ref={heading} id="message-computers-heading" tabIndex={-1}>
        Messages to other computers
      </h2>
      <p>
        Agents here and on these computers can write to each other, over your own <code>ssh</code>.
        Name one in config.toml, then press Connect here.
        {isDesktop &&
          " This list is for messages alone. To open a computer in this app, add it under Other computers."}
      </p>
      {!mayAct && failed === null && <p>Only a paired device can change these.</p>}
      {failed !== null && (
        <p role="alert" className="settings-problem">
          Your computers can&apos;t be shown: {failed}
        </p>
      )}
      {problem !== null && (
        <p role="alert" className="settings-problem">
          The computers in config.toml can&apos;t be used: {problem}.
        </p>
      )}
      {computers.length > 0 && (
        <ul className="programs-list">
          {computers.map((row) => (
            <Computer
              key={row.id}
              row={row}
              is={saysItIs(row, computers)}
              mayAct={mayAct}
              calledThere={calledThere}
              heading={heading}
            />
          ))}
        </ul>
      )}
      {turnedAway.length > 0 && <TurnedAway rows={turnedAway} />}
    </section>
  );
}

interface ComputerProps {
  readonly row: ComputerRow;
  /** The other one here that the computer answering in its place says it is. */
  readonly is: ComputerRow | null;
  readonly mayAct: boolean;
  readonly calledThere: string | null;
  /** Takes the focus from a button that goes once it has done its work. */
  readonly heading: RefObject<HTMLElement | null>;
}

function Computer({ row, is, mayAct, calledThere, heading }: ComputerProps) {
  const { called, ssh, host, said, since, waiting } = row;
  const name = nameOf(row);
  const tries = triesOf(row);
  return (
    <li className="program">
      <h3>{name}</h3>
      <p className="program-said">
        {standingOf(row, is)}
        {waiting > 0 && ` ${waitingOf(waiting)}`}
      </p>
      <Help row={row} is={is} calledThere={calledThere} />
      {said !== null && (
        <p>
          ssh, or that computer, said: <code>{said}</code>
        </p>
      )}
      {(since !== null || tries !== null) && (
        <p>
          {since !== null && `Since ${when(since)}. `}
          {tries}
        </p>
      )}
      {called !== null && <p>It calls itself {called}, and agents write to it by that name.</p>}
      {ssh !== null && (
        <p>
          <code>ssh {ssh}</code>
        </p>
      )}
      {ssh === null && host !== null && host !== name && <p>{host}</p>}
      {mayAct && <Presses row={row} name={name} heading={heading} />}
    </li>
  );
}

/** What the person can do where only they can have it go on. */
function Help({ row, is, calledThere }: Pick<ComputerProps, "row" | "is" | "calledThere">) {
  const { held, ssh, instead } = row;
  if (held === "not_let_in") {
    return (
      <p>
        In a terminal, <code>ssh-add</code> unlocks a key that has a passphrase, and{" "}
        <code>ssh-copy-id {ssh}</code> has that computer let your key in.
      </p>
    );
  }
  if (held === "host_unknown") {
    return (
      <p>
        Run <code>ssh {ssh}</code> once in a terminal. There ssh asks you about a key it never saw,
        and says what to do about one that changed.
      </p>
    );
  }
  if (held === "name_taken") {
    return (
      <p>
        {calledThere !== null && `This computer is called ${calledThere}. `}If one that is gone has
        that name, forget it in Settings there. Else give this one another name in config.toml,
        under <code>[computer]</code>.
      </p>
    );
  }
  if (held === "another_computer" && instead !== null) {
    const gaveUp =
      row.waiting > 0 && " Then what waits for the old one is given up, and each sender is told.";
    if (is !== null) {
      return (
        <p>
          If they are one computer, press Accept
          {is.isConnectedTo && ", or take one of the two out of config.toml"}. If they are two,
          don&apos;t: this one would then get {nameOf(is)}&apos;s messages.{gaveUp}
        </p>
      );
    }
    return (
      <p>
        That one is {instead.name === null ? instead.host : `${instead.name}, on ${instead.host}`}.{" "}
        {row.computerId === null
          ? "Accept it if it is the one you mean."
          : "Accept it if you installed Bazhen anew there."}
        {gaveUp}
      </p>
    );
  }
  return null;
}

type PressesProps = Pick<ComputerProps, "row" | "heading"> & { readonly name: string };

/** What the person can press for a computer, and why the last press did nothing. */
function Presses({ row, name, heading }: PressesProps) {
  const actions = useComputerActions();
  const [pending, setPending] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const { state, ssh, isConnectedTo, computerId, instead, held, waiting } = row;
  const key = row.name;

  const start = (label: string, act: () => Promise<void>) => () => {
    setPending(label);
    setProblem(null);
    act()
      .then(
        () => heading.current?.focus(),
        (error: unknown) => setProblem(notDone(error)),
      )
      .finally(() => setPending(null));
  };
  const button = (label: string, act: () => Promise<void>, variant?: "primary") => (
    <Button
      variant={variant ?? "secondary"}
      aria-label={`${label}, ${name}`}
      isPending={pending === label}
      isDisabled={pending !== null && pending !== label}
      onPress={start(label, act)}
    >
      {label}
    </Button>
  );
  /** Asks first where messages would be given up. */
  const lettingGo = (label: string, act: () => Promise<void>) =>
    waiting === 0 ? (
      button(label, act)
    ) : (
      <ConfirmDialog
        trigger={
          <Button aria-label={`${label}, ${name}`} isPending={pending === label}>
            {label}…
          </Button>
        }
        title={`${label} ${name}?`}
        message={givenUp(waiting)}
        confirm={label}
        destructive
        isDisabled={pending !== null}
        onConfirm={start(label, act)}
      />
    );

  const mayConnect = state === "unconfirmed" || state === "changed";
  const accepted = held === "another_computer" ? instead : null;
  const canForget = ssh === null && !isConnectedTo && state === "away" && computerId !== null;
  return (
    <>
      <div className="settings-actions">
        {key !== null && ssh !== null && (
          <>
            {mayConnect && button("Connect", () => actions.connect(key, ssh), "primary")}
            {accepted !== null &&
              button("Accept", () => actions.connect(key, ssh, accepted.id), "primary")}
            {triesOf(row) !== null && button("Try again", () => actions.retry(key))}
          </>
        )}
        {key !== null && isConnectedTo && lettingGo("Disconnect", () => actions.disconnect(key))}
        {canForget && lettingGo("Forget", () => actions.forget(computerId))}
      </div>
      {problem !== null && (
        <p role="alert" className="settings-problem">
          {problem}
        </p>
      )}
    </>
  );
}

/** Those that connected by themselves and weren't let in. */
function TurnedAway({ rows }: { readonly rows: readonly TurnedAwayRow[] }) {
  return (
    <>
      <h3>Not let in</h3>
      <ul className="programs-list">
        {rows.map(({ id, name, host, why, at }) => (
          <li key={id} className="program">
            <p className="program-said">
              {name === null ? host : `${name}, on ${host}`}, {when(at)}
            </p>
            <p>{TURNED_AWAY[why]}</p>
          </li>
        ))}
      </ul>
    </>
  );
}
