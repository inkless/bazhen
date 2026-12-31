import "./settings.css";
import { Button, IconButton } from "@bazhen/web-ui/Button.tsx";
import { isApple } from "@bazhen/web-ui/keys.ts";
import { SegmentedControl, type Segment } from "@bazhen/web-ui/SegmentedControl.tsx";
import { ColoursSwitch } from "@bazhen/web-ui/ColoursSwitch.tsx";
import { ThemeSwitch } from "@bazhen/web-ui/ThemeSwitch.tsx";
import { type ChangeEvent, type ReactNode, type SubmitEvent, useId, useRef, useState } from "react";
import {
  type DeviceStore,
  type SettingName,
  useDevice,
  useDeviceState,
} from "../../shell/device-settings.ts";
import { BackLink } from "../../shell/BackLink.tsx";
import { PageHead } from "../../shell/PageHead.tsx";
import { ScrollPane } from "../../shell/ScrollPane.tsx";
import type { SizeClass } from "../../shell/Shell.tsx";
import { defaultFontSize } from "../../terminal/font-size.ts";
import { FONT_SIZES } from "../../terminal/settings.ts";
import { useDevices } from "../../subjects/devices.ts";
import { useKeys } from "../../subjects/keys.ts";
import { useHost } from "../../host/hooks.ts";
import { usePresets } from "../../subjects/presets.ts";
import { useSkills } from "../../subjects/skills.ts";
import { useSpending } from "../../subjects/spending.ts";
import { type ThemeOutcome, useThemeChoice } from "../../subjects/theme.ts";
import { failureOf } from "../../subjects/refusal.ts";
import { ConfigFile, ConfigProblem } from "./ConfigFile.tsx";
import { Devices } from "./Devices.tsx";
import { OtherComputers } from "./OtherComputers.tsx";
import { Plugins } from "./Plugins.tsx";
import { Approver } from "./Approver.tsx";
import { PresetList } from "./PresetList.tsx";
import { ProjectOrder } from "./ProjectOrder.tsx";
import { SkillList } from "./SkillList.tsx";
import { SpendingPart } from "./SpendingPart.tsx";
import { ThisBazhen } from "./ThisBazhen.tsx";
import { Updates } from "./Updates.tsx";
import { WhenRead } from "./WhenRead.tsx";

/** The choice that stores nothing, and so leaves the default. */
const UNSET = "unset";

const OPTION_KEY = [
  { id: UNSET, label: "Types characters" },
  { id: "true", label: "Sends Alt" },
] as const;

const KEYS_EXAMPLE = String.raw`{"shift+enter": "\u001b\r"}`;

interface SettingsScreenProps {
  readonly at?: "plugins" | undefined;
  readonly size: SizeClass;
}

/**
 * The theme, the order of the person's projects, the plugins they confirm, the computers
 * the desktop app shows and those they connected for messages, the devices they paired, whether Bazhen
 * looks for updates, what of config.toml doesn't count, and what this device keeps for itself, each
 * setting applied as it is chosen or saved. A config.toml with something wrong in it is said first.
 * At every `size` but compact, whose tabs lead elsewhere, a link goes back to where the person was.
 * It opens at its top, or `at` its plugins.
 */
export function SettingsScreen({ at, size }: SettingsScreenProps) {
  const device = useDevice();
  const { isKept } = useDeviceState(device);
  const devices = useDevices();
  const { read: presets } = usePresets(true);
  const { read: skills } = useSkills(useHost().onShown);
  const spending = useSpending({ days: 7, project: null, limit: 1 });
  const keys = useKeys();
  const configFile = useRef<HTMLElement>(null);
  const keysFileLeft = keys.status !== "loading" && keys.data?.keysFileLeft === true;
  return (
    <div className="settings">
      <PageHead title="Settings" back={size !== "compact" && <BackLink />} />
      <ScrollPane label="Settings">
        <div className="settings-body">
          <WhenRead devices={devices} presets={presets} skills={skills}>
            <ConfigProblem part={configFile} />
            <ThemeSetting />
            <ProjectOrder />
            <PresetList read={presets} />
            <SkillList read={skills} />
            <SpendingPart {...spending} />
            <Plugins isAsked={at === "plugins"} />
            <Approver />
            <OtherComputers />
            <Devices {...devices} />
            <ThisBazhen />
            <Updates />
            <ConfigFile ref={configFile} />
            <p>The settings below are kept in this browser, and each device has its own.</p>
            {!isKept && (
              <p role="alert" className="settings-problem">
                This browser isn't keeping your changes, so they last only until the page closes or
                reloads. Allow this site to store data to keep them.
              </p>
            )}
            <TextField
              device={device}
              name="fontFamily"
              label="Terminal font"
              placeholder={'"Iosevka Term"'}
            >
              A font installed on this device, or a few with commas between them. The font Bazhen
              comes with draws whatever yours lacks, so leave out <code>monospace</code>.
            </TextField>
            <TextSize device={device} />
            <TextField
              device={device}
              name="keyMap"
              label="Terminal keys"
              placeholder={KEYS_EXAMPLE}
              rows={5}
              notice={
                keysFileLeft && (
                  <p>
                    keys.toml isn&apos;t read any more. Move its tables to <code>[keys]</code> in
                    config.toml, for example <code>[terminal]</code> to <code>[keys.terminal]</code>
                    .
                  </p>
                )
              }
            >
              What keys send in a terminal on this device, over <code>[keys.terminal]</code> in
              config.toml, as JSON: <code>{KEYS_EXAMPLE}</code> has Shift+Enter send Esc and Enter.{" "}
              <code>null</code> unbinds a key. The list of keyboard shortcuts shows every key that
              applies.
            </TextField>
            {isApple(navigator.userAgent) && (
              <Choice device={device} name="optionIsMeta" label="Option key" items={OPTION_KEY}>
                In a terminal, Option can type the characters it puts on keys, or send Alt with the
                letter.
              </Choice>
            )}
          </WhenRead>
        </div>
      </ScrollPane>
    </div>
  );
}

/** What to say of `outcome`, or null where nothing is left to do. */
function themeProblem(outcome: ThemeOutcome | null): string | null {
  if (outcome === null) return null;
  if ("error" in outcome) return `The theme wasn't changed. ${failureOf(outcome.error)}`;
  if (outcome.kept === 0) return null;
  const kept =
    outcome.kept === 1
      ? "1 terminal kept its old colors."
      : `${outcome.kept} terminals kept their old colors.`;
  return outcome.kept > outcome.older ? kept : `${kept} Only a new agent or shell takes new ones.`;
}

/** The one theme, for the page on every device, the shells and the agents. */
function ThemeSetting() {
  const id = useId();
  const { choice, outcome } = useThemeChoice();
  const problem = themeProblem(outcome);
  return (
    <section className="settings-item">
      <h2>Theme</h2>
      <ThemeSwitch store={choice} describedBy={`${id}-help`} />
      <ColoursSwitch store={choice} describedBy={`${id}-help`} />
      <p id={`${id}-help`}>
        For Bazhen, its shells and agents, on all your devices. All colors come in light and dark.
        With System, each device follows its own setting, and terminals follow the device you are
        using.
      </p>
      <div role="status">{problem !== null && <p className="settings-problem">{problem}</p>}</div>
      {/* Picking what is already picked does nothing. */}
      {outcome !== null && "kept" in outcome && outcome.kept > outcome.older && (
        <div className="settings-actions">
          <Button onPress={() => choice.choose(choice.theme())}>Try again</Button>
        </div>
      )}
    </section>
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
  // "false" is what storing nothing means too.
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

/** The size of a terminal's text, a pixel more or less at each press. */
function TextSize({ device }: { readonly device: DeviceStore }) {
  const id = useId();
  const { settings, stored } = useDeviceState(device);
  const { why } = stored.fontSize;
  const unset = defaultFontSize();
  const size = settings.terminal.fontSize ?? unset;
  const smaller = useRef<HTMLButtonElement>(null);
  const larger = useRef<HTMLButtonElement>(null);
  const choose = (next: number) => {
    // A button that can't be pressed again, or goes, would drop the focus it has.
    if (next === FONT_SIZES.smallest) larger.current?.focus();
    if (next === FONT_SIZES.largest) smaller.current?.focus();
    if (next === unset) device.forget("fontSize");
    else device.save("fontSize", String(next));
  };
  const useDefault = () => {
    const kept = size === FONT_SIZES.smallest ? larger : smaller;
    kept.current?.focus();
    choose(unset);
  };
  const label = "Terminal text size";
  return (
    <section className="settings-item">
      <h2>{label}</h2>
      <div
        role="group"
        aria-label={label}
        aria-describedby={`${id}-help ${id}-why`}
        className="settings-actions"
      >
        <IconButton
          ref={smaller}
          variant="secondary"
          icon="minus"
          aria-label="Smaller terminal text"
          isDisabled={size === FONT_SIZES.smallest}
          onPress={() => choose(size - 1)}
        />
        <IconButton
          ref={larger}
          variant="secondary"
          icon="plus"
          aria-label="Larger terminal text"
          isDisabled={size === FONT_SIZES.largest}
          onPress={() => choose(size + 1)}
        />
        <span role="status">
          {size} px{size === unset && ", the default on this device"}
        </span>
        {(size !== unset || why !== null) && (
          <Button variant="quiet" onPress={useDefault}>
            Use the default size
          </Button>
        )}
      </div>
      <p id={`${id}-help`}>
        Larger text leaves a program fewer columns. A terminal driven from another device may be
        drawn smaller than this, to fit.
      </p>
      {why !== null && (
        <p id={`${id}-why`} className="settings-problem">
          {unusable(why)} Change the size or use the default to replace it.
        </p>
      )}
    </section>
  );
}

interface TextFieldProps {
  readonly device: DeviceStore;
  readonly name: SettingName;
  readonly label: string;
  readonly placeholder: string;
  /** The lines it shows, for text that may take several. */
  readonly rows?: number;
  /** What to say after its help, or false for nothing. */
  readonly notice?: ReactNode;
  readonly children: ReactNode;
}

/** A setting typed as text, kept as typed until it is saved. */
function TextField({
  device,
  name,
  label,
  placeholder,
  rows,
  notice = false,
  children,
}: TextFieldProps) {
  const id = useId();
  const { text, why } = useDeviceState(device).stored[name];
  /** What is typed and not saved, or null, which shows what is stored, as another tab changes it too. */
  const [draft, setDraft] = useState<string | null>(null);
  const [refusal, setRefusal] = useState<string | null>(null);
  const [done, setDone] = useState("");
  const input = useRef<HTMLInputElement & HTMLTextAreaElement>(null);
  const useDefault = () => {
    device.forget(name);
    setDraft(null);
    setRefusal(null);
    setDone("Using the default.");
  };
  const submit = (event: SubmitEvent<HTMLFormElement>) => {
    event.preventDefault();
    const typed = draft ?? text ?? "";
    if (typed.trim() === "") {
      useDefault();
      return;
    }
    const refused = device.save(name, typed);
    setRefusal(refused);
    if (refused === null) {
      setDraft(null);
      setDone(device.current().isKept ? "Applied." : "Applied, but only until this page closes.");
      return;
    }
    setDraft(typed);
    setDone("");
    input.current?.focus();
  };
  const stored = draft === null && why !== null ? unusable(why) : null;
  const problem = refusal === null ? stored : `Not saved: ${refusal}.`;
  const field = {
    id: `${id}-text`,
    value: draft ?? text ?? "",
    placeholder,
    "aria-invalid": problem !== null,
    "aria-describedby": `${id}-help ${id}-why`,
    autoCapitalize: "off",
    autoCorrect: "off",
    autoComplete: "off",
    spellCheck: false,
    onChange: (event: ChangeEvent<HTMLInputElement | HTMLTextAreaElement>) => {
      setDraft(event.target.value);
      setRefusal(null);
      setDone("");
    },
  };
  return (
    <form className="settings-item" onSubmit={submit}>
      <h2>
        <label htmlFor={field.id}>{label}</label>
      </h2>
      {rows === undefined ? (
        <input ref={input} {...field} />
      ) : (
        <textarea ref={input} {...field} rows={rows} />
      )}
      <p id={`${id}-help`}>{children}</p>
      {notice}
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
