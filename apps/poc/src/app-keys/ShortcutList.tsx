import { useId, useState } from "react";
import { isApple } from "@bazhen/web-ui/keys.ts";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { Kbd } from "@bazhen/web-ui/Kbd.tsx";
import { SearchField } from "@bazhen/web-ui/SearchField.tsx";
import { SegmentedControl } from "@bazhen/web-ui/SegmentedControl.tsx";
import { Sheet } from "@bazhen/web-ui/Sheet.tsx";
import { useAppKey } from "./AppKeys.tsx";
import { type ShortcutGroup, shortcutGroups } from "./shortcuts.ts";
import { chordFor } from "./table.ts";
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
  /** Offer the Mac / Linux switch, where a keyboard may be either: on a desktop, not a phone. */
  platformChoice: boolean;
  /** The keys drawn first: the device's own. */
  apple?: boolean;
  /** What the filter holds as it opens, for a story. */
  filter?: string;
}

/** The app's keys, by group, in a sheet: filtered as the field is typed in, for Mac or Linux. */
export function ShortcutList({
  isOpen,
  onOpenChange,
  side,
  platformChoice,
  apple = isApple(navigator.userAgent),
  filter = "",
}: ShortcutListProps) {
  return (
    <Sheet side={side} title="Keyboard shortcuts" isOpen={isOpen} onOpenChange={onOpenChange}>
      <Shortcuts platformChoice={platformChoice} apple={apple} filter={filter} />
    </Sheet>
  );
}

/** The sheet's body, drawn afresh at each opening, so the filter starts empty each time. */
function Shortcuts(props: { platformChoice: boolean; apple: boolean; filter: string }) {
  const [filter, setFilter] = useState(props.filter);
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

/**
 * The shortcut list and what opens it: its key from anywhere, and a Keys button. On a phone
 * there's no button, but a phone with a keyboard still opens it by its key.
 */
export function KeyboardShortcuts({ onePane }: { onePane: boolean }) {
  const [isOpen, setOpen] = useState(false);
  useAppKey("shortcuts", () => setOpen(true));
  const kbd = chordFor("shortcuts");
  return (
    <>
      {!onePane && (
        <Button
          variant="quiet"
          icon="keyboard"
          {...(kbd !== undefined && { kbd })}
          onPress={() => setOpen(true)}
        >
          Keys
        </Button>
      )}
      <ShortcutList
        isOpen={isOpen}
        onOpenChange={setOpen}
        side={onePane ? "bottom" : "end"}
        platformChoice={!onePane}
      />
    </>
  );
}
