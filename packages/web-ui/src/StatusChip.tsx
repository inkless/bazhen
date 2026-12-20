import { Icon } from "./Icon.tsx";
import type { IconName } from "./icons.generated.tsx";
import { Lamp } from "./Lamp.tsx";
import type { LampState, Tone } from "./tone.ts";

/** A chip leads with a lamp or an icon, never both. */
type Lead =
  | { lamp?: never; icon?: never }
  | { lamp: LampState; icon?: never }
  | { lamp?: never; icon: IconName };

/**
 * `subtle` is the tone's tint behind its text; `solid` its fill, for a status that must stand out.
 * A lamp is drawn in the tone's solid colour, which a solid chip would hide, so it takes none.
 */
type Variant = { variant?: "subtle" } | { variant: "solid"; lamp?: never };

export type StatusChipProps = {
  tone: Tone;
  label: string;
} & Lead &
  Variant;

/**
 * A status in words. The label carries the meaning; the tone repeats it. It is static: a chip that
 * opens something is a Button drawn as a chip.
 */
export function StatusChip({ tone, label, variant = "subtle", lamp, icon }: StatusChipProps) {
  return (
    <span className="status-chip" data-tone={tone} data-variant={variant}>
      {lamp !== undefined ? (
        <Lamp state={lamp} />
      ) : (
        icon !== undefined && <Icon name={icon} size="sm" />
      )}
      {label}
    </span>
  );
}
