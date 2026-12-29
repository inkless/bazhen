import { Button } from "@bazhen/web-ui/Button.tsx";
import { ConfirmDialog } from "@bazhen/web-ui/ConfirmDialog.tsx";
import { Switch } from "@bazhen/web-ui/Switch.tsx";
import { type ReactNode, useState } from "react";
import type { DesktopComputer } from "../../host/desktop-bridge.ts";
import { type ComputerRow, useComputerActions } from "../../subjects/computers.ts";
import {
  givenUp,
  keyRefused,
  mayRetry,
  notDone,
  standingOf,
  waitingOf,
  writtenAs,
} from "./computer-words.ts";

interface ComputerMessagesProps {
  /** What the page calls the computer. */
  readonly name: string;
  /** How messages stand with it; null where they were never turned on. */
  readonly row: ComputerRow | null;
  /** The computer as the desktop app has it; null where it isn't in this page's app. */
  readonly inApp: DesktopComputer | null;
  readonly mayAct: boolean;
  /** What other computers call this one, or null. */
  readonly calledThere: string | null;
  /** Why agents don't write to it by the name the person gave it last, where they don't. */
  readonly misnamed?: string | null;
  /** Once messages are off with one that isn't in the app, whose row then goes. */
  readonly onGone?: (() => void) | undefined;
  /** Whether the person can turn it on again only in the desktop app, which has its ssh. */
  readonly isOneWay?: boolean;
}

/** A press that failed: the state it asked for, if one, and why. */
interface Failure {
  readonly on: boolean | null;
  readonly why: string;
}

/**
 * Whether agents here and on another computer can write to each other, and why they can't now. The
 * switch draws what the daemon says, never what was only pressed.
 */
export function ComputerMessages(props: ComputerMessagesProps) {
  const { name, row, inApp, mayAct, calledThere, onGone, isOneWay = false } = props;
  const { misnamed = null } = props;
  const actions = useComputerActions();
  const [pending, setPending] = useState<"switch" | "retry" | "ssh" | null>(null);
  const [failure, setFailure] = useState<Failure | null>(null);
  const [isAsking, setAsking] = useState(false);
  const isOn = row !== null;
  const waiting = row?.waiting ?? 0;

  const start = (
    what: NonNullable<typeof pending>,
    on: boolean | null,
    act: () => Promise<void>,
  ) => {
    if (pending !== null) return;
    setPending(what);
    setFailure(null);
    act()
      .then(
        () => {
          if (on === false && inApp === null) onGone?.();
        },
        (error: unknown) => setFailure({ on, why: notDone(error) }),
      )
      .finally(() => setPending(null));
  };
  const turnOn = ({ id, destination }: DesktopComputer) =>
    actions.connect(id, { ssh: destination, name });
  const useSshOf = ({ id, destination }: DesktopComputer) =>
    actions.change(id, { ssh: destination });
  const turnOff = () => {
    if (row !== null) start("switch", false, () => actions.disconnect(row.id));
  };
  const isLast = isOneWay && row !== null && row.ssh !== null;
  const press = (on: boolean) => {
    if (on && inApp !== null) start("switch", true, () => turnOn(inApp));
    if (on) return;
    if (waiting > 0 || isLast) setAsking(true);
    else turnOff();
  };
  /** The person turned it on at that computer, whose line would only come again. */
  const isTheirs = row !== null && row.ssh === null && row.state === "connected";
  const isElsewhere =
    row !== null && row.ssh !== null && inApp !== null && row.ssh !== inApp.destination;
  return (
    <div className="computer-messages">
      <Switch
        label={
          <>
            Agents can write to each other
            <span className="visually-hidden">, {name}</span>
          </>
        }
        isSelected={isOn}
        isDisabled={!mayAct || isTheirs}
        onChange={press}
      />
      {row !== null && <Standing row={row} name={name} inApp={inApp} calledThere={calledThere} />}
      {isElsewhere && (
        <p>
          Messages still go by <code>ssh {row.ssh}</code>.
        </p>
      )}
      {row !== null && misnamed !== null && (
        <p role="alert" className="settings-problem">
          {misnamed}
        </p>
      )}
      {mayAct && row !== null && (isElsewhere || mayRetry(row)) && (
        <div className="settings-actions">
          {isElsewhere && (
            <Button
              size="sm"
              isPending={pending === "ssh"}
              onPress={() => start("ssh", null, () => useSshOf(inApp))}
            >
              Use <code>ssh {inApp.destination}</code>
            </Button>
          )}
          {mayRetry(row) && (
            <Button
              size="sm"
              aria-label={`Try again, ${name}`}
              isPending={pending === "retry"}
              onPress={() => start("retry", null, () => actions.retry(row.id))}
            >
              Try again
            </Button>
          )}
        </div>
      )}
      {failure !== null && failure.on !== isOn && (
        <p role="alert" className="settings-problem">
          {failure.why}
        </p>
      )}
      <ConfirmDialog
        isOpen={isAsking}
        onOpenChange={setAsking}
        title={`Turn off messages with ${name}?`}
        message={
          <>
            {waiting > 0 && <p>{givenUp(waiting)}</p>}
            {isLast && <p>To turn it on again, use the desktop app.</p>}
          </>
        }
        confirm="Turn off"
        destructive
        isDisabled={pending !== null}
        onConfirm={turnOff}
      />
    </div>
  );
}

type StandingProps = Pick<ComputerMessagesProps, "name" | "inApp" | "calledThere"> & {
  readonly row: ComputerRow;
};

function Standing({ row, name, inApp, calledThere }: StandingProps) {
  const stands = standingOf(row, name);
  const address = writtenAs(row, name);
  const waits = row.waiting > 0 ? waitingOf(row.waiting) : null;
  return (
    <>
      {(stands !== null || waits !== null) && (
        <p className="program-said">{[stands, waits].filter((part) => part !== null).join(" ")}</p>
      )}
      <Help row={row} inApp={inApp} calledThere={calledThere} />
      {row.said !== null && (
        <p>
          ssh, or that computer, said: <code>{row.said}</code>
        </p>
      )}
      {address !== null && (
        <p>
          Agents write to it as <code>{address}</code>.
        </p>
      )}
    </>
  );
}

/** What the person can do where only they can have it go on. */
function Help({ row, inApp, calledThere }: Omit<StandingProps, "name">): ReactNode {
  const { held, ssh } = row;
  if (held === "not_let_in") return <KeyHelp row={row} inApp={inApp} />;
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
        that name, turn it off in Settings there. Else give this one another name in config.toml,
        under <code>[computer]</code>.
      </p>
    );
  }
  if (held === "another_computer") {
    return (
      <p>
        {inApp === null
          ? "If you installed it anew, turn this off, then add it again in the desktop app."
          : "If you installed it anew, remove this computer and add it again."}
      </p>
    );
  }
  return null;
}

/** Why ssh may not be let in here, by whether the app is, which goes by the same ssh. */
function KeyHelp({ row, inApp }: Pick<StandingProps, "row" | "inApp">) {
  const ssh = <code>ssh {row.ssh}</code>;
  const refresh = <code>bazhen env refresh</code>;
  if (keyRefused(row)) {
    return <p>The program that holds your key refused. Allow it there, then press Try again.</p>;
  }
  if (inApp !== null && !inApp.isAway && inApp.destination === row.ssh) {
    return (
      <p>
        The app gets in there, but Bazhen, which carries the messages, doesn&apos;t. It may not know
        the program that holds your key. Run {refresh} in a terminal app where {ssh} gets in, then
        press Try again.
      </p>
    );
  }
  return (
    <p>
      In a terminal, <code>ssh-add</code> unlocks a key that has a passphrase, and{" "}
      <code>ssh-copy-id {row.ssh}</code> has that computer let your key in.
      {inApp === null && (
        <>
          {" "}
          If {ssh} gets in from a terminal on this computer, run {refresh} there.
        </>
      )}
    </p>
  );
}
