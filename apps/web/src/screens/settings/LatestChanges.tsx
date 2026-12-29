import type { ProgramChangeRow } from "../../subjects/programs.ts";
import { when } from "./program-words.ts";
import "./programs.css";

/** Each opens to when its device paired and its id, which tell apart two of one name. */
export function Latest({ changes }: { changes: readonly Omit<ProgramChangeRow, "file">[] }) {
  return (
    <>
      <h3>Latest confirmations and stops</h3>
      <p>
        If you didn&apos;t make one of these, press Stop, then remove its device under Devices. Open
        its line for when that one paired.
      </p>
      <ul className="programs-changes">
        {changes.map(({ id, name, stopped, at, deviceId, deviceName, devicePairedAt }) => (
          <li key={id}>
            <details>
              <summary>
                {name} {stopped ? "stopped" : "confirmed"} on {deviceName}, {when(at)}
              </summary>
              <p>
                Paired {when(devicePairedAt)}, <code>{deviceId}</code>
              </p>
            </details>
          </li>
        ))}
      </ul>
    </>
  );
}
