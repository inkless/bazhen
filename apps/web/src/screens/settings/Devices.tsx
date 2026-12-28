import { Button } from "@bazhen/web-ui/Button.tsx";
import { ConfirmDialog } from "@bazhen/web-ui/ConfirmDialog.tsx";
import { type RefObject, useRef, useState } from "react";
import { useHost } from "../../host/hooks.ts";
import { type Device, type Devices as DevicesRead, useDevices } from "../../subjects/devices.ts";
import { refusalOf } from "../../subjects/refusal.ts";
import { messageOf, when } from "./program-words.ts";
import "./devices.css";

/**
 * The browsers let in with a code, each until it is removed here or expires, and the desktop apps on
 * other computers, each until it is removed.
 */
export function Devices() {
  const { devices, failed, remove } = useDevices();
  const isDesktop = useHost().platform.host === "desktop";
  const heading = useRef<HTMLHeadingElement>(null);
  if (devices === null && failed === null) return null;
  const rows = (of: readonly Device[]) => (
    <ul>
      {of.map((device) => (
        <Row
          key={device.id}
          device={device}
          isThis={device.id === devices?.thisDevice}
          remove={remove}
          heading={heading}
        />
      ))}
    </ul>
  );
  return (
    <section className="devices" aria-labelledby="devices-heading">
      <h2 ref={heading} id="devices-heading" tabIndex={-1}>
        Devices
      </h2>
      {failed === "unpaired" && isDesktop ? (
        <p>
          Bazhen didn&apos;t let this app in by itself, so your devices can&apos;t be shown here.
          The app may be older than Bazhen: quit it and open it again. In a terminal,{" "}
          <code>bazhen devices</code> lists them too.
        </p>
      ) : failed === "unpaired" ? (
        <p>
          Only a paired browser can see and remove paired devices here, and this one isn&apos;t
          paired. In a terminal, <code>bazhen devices</code> lists them and{" "}
          <code>bazhen devices pair</code> prints a code to pair one.
        </p>
      ) : (
        <p>
          {devices?.working.length === 0 && "No device is paired. "}A paired device can do anything
          you can here. To pair one, run <code>bazhen devices pair</code> in a terminal on the
          computer Bazhen runs on, and enter the code on the device.
        </p>
      )}
      {isDesktop && devices !== null && !isListed(devices) && (
        <p>This window is the desktop app. It gets in by itself, so it isn&apos;t in the list.</p>
      )}
      {failed !== null && failed !== "unpaired" && (
        <p role="alert" className="settings-problem">
          {devices === null ? "Your devices can't be shown" : "This list may be out of date"}:{" "}
          {failed.why}
        </p>
      )}
      {devices !== null && devices.working.length > 0 && rows(devices.working)}
      {devices !== null && devices.expired.length > 0 && (
        <details>
          <summary>Expired ({devices.expired.length})</summary>
          <p>These must pair again to get in.</p>
          {rows(devices.expired)}
        </details>
      )}
    </section>
  );
}

/** Whether the browser this page is in is among the devices. */
const isListed = ({ working, expired, thisDevice }: DevicesRead) =>
  [...working, ...expired].some(({ id }) => id === thisDevice);

interface RowProps {
  readonly device: Device;
  /** Whether it is the browser this page is in. */
  readonly isThis: boolean;
  readonly remove: (id: string) => Promise<void>;
  /** Takes the focus from a row's button as the row goes. */
  readonly heading: RefObject<HTMLElement | null>;
}

function Row({ device, isThis, remove, heading }: RowProps) {
  const [isRemoving, setRemoving] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const { id, kind, name, origin, pairedAt, lastSeenAt } = device;
  const press = () => {
    setRemoving(true);
    setProblem(null);
    remove(id).then(
      () => heading.current?.focus(),
      (error: unknown) => {
        setRemoving(false);
        setProblem(notRemoved(error));
      },
    );
  };
  return (
    <li>
      <div className="device-about">
        <h3>
          {name}
          {isThis && <span className="device-this"> This device</span>}
        </h3>
        {kind === "computer" && <p>Desktop app on another computer</p>}
        <p>Last used {when(lastSeenAt)}</p>
        <p>
          Paired {when(pairedAt)}
          {origin !== null && ` at ${origin}`}
        </p>
        {problem !== null && (
          <p role="alert" className="settings-problem">
            {problem}
          </p>
        )}
      </div>
      <ConfirmDialog
        trigger={
          <Button aria-label={`Remove, ${name}`} isPending={isRemoving}>
            Remove…
          </Button>
        }
        title={isThis ? "Remove the device you are on?" : `Remove ${name}?`}
        message={removalOf(device, isThis)}
        confirm={isThis ? "Sign out and remove" : "Remove"}
        destructive
        isDisabled={isRemoving}
        onConfirm={press}
      />
    </li>
  );
}

/** What the removal of `device` does, `isThis` being the one the person is on. */
function removalOf({ kind, name }: Device, isThis: boolean): string {
  if (kind === "computer") {
    return isThis
      ? `This is the desktop app on ${name}, which you are using now. It is signed out at once. To get back in, add this computer to it again.`
      : "Its desktop app is signed out at once. To get back in, this computer must be added to it again.";
  }
  return isThis
    ? `This is ${name}, the browser you are using now. It is signed out at once, and you need a new code from the computer Bazhen runs on to get back in.`
    : "It is signed out at once, and needs a new code to pair again.";
}

/** Why a removal failed, or that nobody knows: a lost answer has no code of the daemon's. */
function notRemoved(error: unknown): string {
  const isRefused = typeof refusalOf(error).code === "string";
  return `${isRefused ? "It wasn't removed" : "It isn't known whether it was removed"}: ${messageOf(error)}`;
}
