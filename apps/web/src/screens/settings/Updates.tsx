import { Switch } from "@bazhen/web-ui/Switch.tsx";
import { useState } from "react";
import { WhatsNew } from "../../shell/NewVersion.tsx";
import { versionWord } from "../../shell/new-version-words.ts";
import { refusalOf } from "../../subjects/refusal.ts";
import { type Updates as Look, useUpdateActions, useUpdates } from "../../subjects/updates.ts";
import { messageOf } from "./program-words.ts";

/** A press that failed: what it asked for, and the error it failed with. */
interface Failure {
  readonly on: boolean;
  readonly error: unknown;
}

/** Why the switch isn't as a press asked, or that nobody knows: a lost answer has no code. */
function failed({ on, error }: Failure): string {
  const said =
    typeof refusalOf(error).code === "string"
      ? `This is still ${on ? "off" : "on"}`
      : `It isn't known whether this went ${on ? "on" : "off"}`;
  return `${said}: ${messageOf(error)}`;
}

/**
 * Whether Bazhen looks once a day for a newer version, with what leaves the computer for that, and
 * the newer one it found, closed at the page's head or not. Nothing where it never looks, as in a
 * checkout.
 */
export function Updates() {
  const updates = useUpdates();
  if (updates.status !== "ready" || updates.data.looking === "never") return null;
  return <Part {...updates.data} />;
}

function Part({ looking, newer }: Look) {
  const isOn = looking === "on";
  const { look } = useUpdateActions();
  const [failure, setFailure] = useState<Failure | null>(null);
  const press = (on: boolean) => {
    setFailure(null);
    look(on).catch((error: unknown) => setFailure({ on, error }));
  };
  return (
    <section className="settings-item">
      <h2>Updates</h2>
      <Switch
        label="Look for updates once a day"
        help="Bazhen asks GitHub for one small file. GitHub sees your internet address and the time, nothing else of yours. Nothing is installed."
        isSelected={isOn}
        onChange={press}
      />
      {failure !== null && failure.on !== isOn && (
        <p role="alert" className="settings-problem">
          {failed(failure)}
        </p>
      )}
      {newer !== null && (
        <p>
          Bazhen {versionWord(newer.version)} is here. <WhatsNew update={newer} />
        </p>
      )}
    </section>
  );
}
