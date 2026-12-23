import "./settings.css";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { isApple } from "@bazhen/web-ui/keys.ts";
import { SegmentedControl, type Segment } from "@bazhen/web-ui/SegmentedControl.tsx";
import { type ReactNode, type SubmitEvent, useId, useRef, useState } from "react";
import {
  type DeviceStore,
  type SettingName,
  useDevice,
  useDeviceState,
} from "../../shell/device-settings.ts";
import { ScrollPane } from "../../shell/ScrollPane.tsx";

/** The choice that stores nothing, and so leaves the default. */
const UNSET = "unset";

const THEMES = [
  { id: UNSET, label: "System" },
  { id: "light", label: "Light" },
  { id: "dark", label: "Dark" },
] as const;

const TERMINAL_THEMES = [
  { id: UNSET, label: "Default" },
  { id: "light", label: "Light" },
  { id: "dark", label: "Dark" },
] as const;

const OPTION_KEY = [
  { id: UNSET, label: "Types characters" },
  { id: "true", label: "Sends Alt" },
] as const;

/** What this device keeps for itself, each setting applied as it is chosen or saved. */
export function SettingsScreen() {
  const device = useDevice();
  const { isKept } = useDeviceState(device);
  return (
    <div className="settings">
      <header className="settings-head">
        <h1>Settings</h1>
      </header>
      <ScrollPane label="Settings">
        <div className="settings-body">
          <p>These are kept in this browser, and apply on this device alone.</p>
          {!isKept && (
            <p role="alert" className="settings-problem">
              This browser isn't keeping your changes, so they last only until the page closes or
              reloads. Allow this site to store data to keep them.
            </p>
          )}
          <Choice device={device} name="theme" label="Page theme" items={THEMES} />
          <Choice
            device={device}
            name="terminalTheme"
            label="Terminal theme"
            items={TERMINAL_THEMES}
          >
            For the agents and shells you start, respawn or relaunch from this device. One that is
            running keeps its theme. By default a new one is dark.
          </Choice>
          <FontField device={device} />
          {isApple(navigator.userAgent) && (
            <Choice device={device} name="optionIsMeta" label="Option key" items={OPTION_KEY}>
              In a terminal, Option can type the characters it puts on keys, or send Alt with the
              letter.
            </Choice>
          )}
        </div>
      </ScrollPane>
    </div>
  );
}

interface ChoiceProps {
  readonly device: DeviceStore;
  readonly name: SettingName;
  readonly label: string;
  readonly items: readonly Segment<string>[];
  /** What the choice changes, where its label doesn't say it all. */
  readonly children?: ReactNode;
}

/** A setting of a few values, applied as one is picked; a stored one it can't use picks none. */
function Choice({ device, name, label, items, children }: ChoiceProps) {
  const id = useId();
  const { text, why } = useDeviceState(device).stored[name];
  // "false" and "system" are what storing nothing means too.
  const picked = items.some((item) => item.id === text) ? text : UNSET;
  return (
    <section className="settings-item">
      <h2>{label}</h2>
      <SegmentedControl
        mode="radio"
        label={label}
        describedBy={`${id}-help ${id}-why`}
        items={items}
        selected={why === null ? (picked ?? UNSET) : ""}
        onSelect={(value) => {
          if (value === UNSET) device.forget(name);
          else device.save(name, value);
        }}
      />
      {children !== undefined && <p id={`${id}-help`}>{children}</p>}
      {why !== null && (
        <p id={`${id}-why`} className="settings-problem">
          {unusable(why)} Pick one to replace it.
        </p>
      )}
    </section>
  );
}

const unusable = (why: string) => `What is stored can't be used, so the default applies: ${why}.`;

/** The font terminals are drawn in, kept as typed until it is saved. */
function FontField({ device }: { device: DeviceStore }) {
  const id = useId();
  const { text, why } = useDeviceState(device).stored.fontFamily;
  /** What is typed and not saved, or null, which shows what is stored, as another tab changes it too. */
  const [draft, setDraft] = useState<string | null>(null);
  const [refusal, setRefusal] = useState<string | null>(null);
  const [done, setDone] = useState("");
  const input = useRef<HTMLInputElement>(null);
  const say = (what: string) =>
    setDone(device.current().isKept ? `${what}.` : `${what}, but only until this page closes.`);
  const useDefault = () => {
    device.forget("fontFamily");
    setDraft(null);
    setRefusal(null);
    say("Using the default");
  };
  const submit = (event: SubmitEvent<HTMLFormElement>) => {
    event.preventDefault();
    const typed = draft ?? text ?? "";
    if (typed.trim() === "") {
      useDefault();
      return;
    }
    const refused = device.save("fontFamily", typed);
    setRefusal(refused);
    if (refused === null) {
      setDraft(null);
      say("Applied");
      return;
    }
    setDraft(typed);
    setDone("");
    input.current?.focus();
  };
  const stored = draft === null && why !== null ? unusable(why) : null;
  const problem = refusal === null ? stored : `Not saved: ${refusal}.`;
  return (
    <form className="settings-item" onSubmit={submit}>
      <h2>
        <label htmlFor={`${id}-font`}>Terminal font</label>
      </h2>
      <input
        ref={input}
        id={`${id}-font`}
        value={draft ?? text ?? ""}
        placeholder={'"Iosevka Term"'}
        aria-invalid={problem !== null}
        aria-describedby={`${id}-help ${id}-why`}
        autoCapitalize="off"
        autoCorrect="off"
        autoComplete="off"
        spellCheck={false}
        onChange={(event) => {
          setDraft(event.target.value);
          setRefusal(null);
          setDone("");
        }}
      />
      <p id={`${id}-help`}>
        A font installed on this device, or a few with commas between them. The font Bazhen comes
        with draws whatever yours lacks, so leave out <code>monospace</code>.
      </p>
      {problem !== null && (
        <p id={`${id}-why`} role="alert" className="settings-problem">
          {problem}
        </p>
      )}
      <div className="settings-actions">
        <Button type="submit">Save</Button>
        <Button variant="quiet" onPress={useDefault}>
          Use the default
        </Button>
        <span role="status">{done}</span>
      </div>
    </form>
  );
}
