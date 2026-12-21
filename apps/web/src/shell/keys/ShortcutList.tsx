import { useId, useState } from "react";
import { isApple } from "@bazhen/web-ui/keys.ts";
import { SearchField } from "@bazhen/web-ui/SearchField.tsx";
import { SegmentedControl } from "@bazhen/web-ui/SegmentedControl.tsx";
import { Kbd } from "@bazhen/web-ui/Kbd.tsx";
import { Sheet } from "@bazhen/web-ui/Sheet.tsx";
import { type ShortcutGroup, shortcutGroups } from "./shortcuts.ts";
import "./ShortcutList.css";

type Platform = "mac" | "linux";

const PLATFORMS = [
  { id: "mac", label: "Mac" },
  { id: "linux", label: "Linux" },
] as const;

export interface ShortcutListProps {
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
  /** `bottom` on a phone, `end` beside the work elsewhere. */
  side: "end" | "bottom";
  /** Offer the Mac / Linux switch, where a keyboard may be either: not on a phone. */
  platformChoice: boolean;
  /** The keys drawn first: the device's own. */
  apple?: boolean;
}

/**
 * The app's keys, by group, in a sheet: filtered as the field is typed in, for Mac or Linux. Ported
 * from the proof of concept's (`apps/poc/src/app-keys/ShortcutList.tsx`), which goes with it.
 */
export function ShortcutList({
  isOpen,
  onOpenChange,
  side,
  platformChoice,
  apple = isApple(navigator.userAgent),
}: ShortcutListProps) {
  return (
    <Sheet side={side} title="Keyboard shortcuts" isOpen={isOpen} onOpenChange={onOpenChange}>
      <Shortcuts platformChoice={platformChoice} apple={apple} />
    </Sheet>
  );
}

/** The sheet's body, drawn afresh at each opening, so the filter starts empty each time. */
function Shortcuts(props: { platformChoice: boolean; apple: boolean }) {
  const [filter, setFilter] = useState("");
  const [platform, setPlatform] = useState<Platform>(props.apple ? "mac" : "linux");
  const apple = platform === "mac";
  const groups = shortcutGroups(filter, apple);
  return (
    <div className="shortcut-list">
      <div className="shortcut-controls">
        <SearchField
          label="Filter shortcuts"
          value={filter}
          onChange={setFilter}
          placeholder="Action or key"
          autoFocus
        />
        {props.platformChoice && (
          <SegmentedControl
            mode="radio"
            label="Keys for"
            items={PLATFORMS}
            selected={platform}
            onSelect={setPlatform}
          />
        )}
      </div>
      {/* Drawn while it is empty too, so a filter that empties the list is read out. */}
      <p className="shortcut-empty" role="status">
        {groups.length === 0 && `No shortcut matches “${filter}”.`}
      </p>
      {groups.map((group) => (
        <Group key={group.group} {...group} apple={apple} />
      ))}
    </div>
  );
}

function Group({ group, rows, apple }: ShortcutGroup & { apple: boolean }) {
  const heading = useId();
  return (
    <section className="shortcut-group" aria-labelledby={heading}>
      <h3 id={heading}>{group}</h3>
      <dl>
        {rows.map((row) => (
          <div key={row.action} className="shortcut-row">
            <dt>{row.label}</dt>
            <dd className="shortcut-keys">
              {row.chords.map((chord) => (
                <Kbd key={chord} chord={chord} apple={apple} />
              ))}
            </dd>
            {row.caveat !== undefined && (
              <dd className="shortcut-caveat">
                <strong>Needs testing:</strong> {row.caveat}
              </dd>
            )}
          </div>
        ))}
      </dl>
    </section>
  );
}
