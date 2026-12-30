import type { ListedLauncher } from "@bazhen/protocol/web";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { type Connecting, useConnecting } from "../../subjects/elsewhere.ts";
import { failureOf } from "../needs-you/NeedRowView.tsx";
import { FirstStart, isFirstStart } from "./LauncherWords.tsx";
import "./connect-launcher.css";

export interface ConnectLauncherProps {
  /** A launcher of another computer whose entry has a command that opens the way there. */
  readonly launcher: ListedLauncher;
  /** Why there is no way now, where that isn't said beside this. */
  readonly why?: string;
  /** What is said once the way is open, where this stays. */
  readonly after?: string;
  readonly isDisabled?: boolean;
  readonly onConnected?: () => void;
  /** Has the launchers read again, as one that changed is refused until it is shown again. */
  readonly onAskAgain: () => void;
}

/** `seconds` as a person reads them. */
function lasting(seconds: number): string {
  const [min, s] = [Math.floor(seconds / 60), seconds % 60];
  if (min === 0) return `${s} s`;
  return s === 0 ? `${min} min` : `${min} min ${s} s`;
}

/** Why it isn't connected after a try; null before one. */
function failureOfTry(now: Connecting, name: string): string | null {
  if (now.state === "refused") return failureOf(now.error);
  if (now.state !== "failed") return null;
  return now.why === null
    ? "Bazhen no longer knows of it: its launcher changed or Bazhen was restarted. Connect again."
    : `${name} isn't connected. ${now.why}`;
}

/**
 * Opens the way to a launcher's computer when it is told to, as that may start the computer, and
 * says how long it takes meanwhile.
 */
export function ConnectLauncher(props: ConnectLauncherProps) {
  const { launcher, why, after, isDisabled = false, onConnected, onAskAgain } = props;
  const { name, digest, connect: command } = launcher;
  const way = digest === null ? null : { name, digest };
  const { now, connect } = useConnecting(way, {
    onConnected: () => onConnected?.(),
    onRefused: onAskAgain,
  });
  if (now.state === "asking") return null;
  if (now.state === "connecting") {
    return (
      <div className="connect-launcher">
        <p>
          <span role="status">Connecting to {name}…</span> {lasting(now.forSeconds)}
        </p>
        <p className="connect-launcher-hint">It goes on if you close this.</p>
      </div>
    );
  }
  if (now.state === "connected") {
    return (
      <div className="connect-launcher">
        <p role="status">{after ?? `${name} is connected.`}</p>
      </div>
    );
  }
  const failure = failureOfTry(now, name);
  const said = failure ?? why;
  return (
    <div className="connect-launcher">
      {said !== undefined && <p role={failure === null ? undefined : "alert"}>{said}</p>}
      <p className="connect-launcher-hint">
        Connecting may start its computer, which can take minutes.
      </p>
      {isFirstStart(launcher) && command !== undefined && (
        <p className="connect-launcher-hint">
          <FirstStart launcher={launcher} action="Connect" command={command} />
        </p>
      )}
      <Button size="sm" isDisabled={isDisabled || way === null} onPress={connect}>
        Connect
      </Button>
    </div>
  );
}
