import { Button, IconButton } from "@bazhen/web-ui/Button.tsx";
import { chordLabel } from "@bazhen/web-ui/chord.ts";
import type { IconName } from "@bazhen/web-ui/icons.generated.tsx";
import { canonical, isApple } from "@bazhen/web-ui/keys.ts";
import { Tooltip } from "@bazhen/web-ui/Tooltip.tsx";
import { type Ref, useId } from "react";
import { useHintFor } from "./keys/hint.ts";
import type { AppAction } from "./keys/table.ts";

export interface PanelButtonProps {
  /** What the panel is called. */
  readonly panel: string;
  /** What the button says, where that is more than the panel's name. */
  readonly label?: string;
  /** Drawn alone, with the name for a reader. */
  readonly icon?: IconName;
  readonly isOpen: boolean;
  /** Shows or hides it, as its key does. */
  readonly onToggle: () => void;
  readonly action: AppAction;
  readonly ref?: Ref<HTMLButtonElement> | undefined;
}

/**
 * Shows and hides a panel: pressed while it is open, with its key in its tooltip. A press leaves
 * focus where it was, so someone typing in a terminal goes on.
 */
export function PanelButton({
  panel,
  label = panel,
  icon,
  isOpen,
  onToggle,
  action,
  ref,
}: PanelButtonProps) {
  const id = useId();
  const { kbd } = useHintFor()(action);
  const isKey = kbd !== undefined && canonical(kbd, "app") !== null;
  const key = isKey ? chordLabel(kbd, isApple(navigator.userAgent)) : undefined;
  const shared = {
    ...(ref !== undefined && { ref }),
    onPress: onToggle,
    preventFocusOnPress: true,
    "aria-pressed": isOpen,
    ...(key && { "aria-describedby": id }),
  };
  const does = `${isOpen ? "Hide" : "Show"} ${panel}`;
  return (
    <>
      <Tooltip text={key ? `${does} (${key.shown})` : does} placement="bottom">
        {icon === undefined ? (
          <Button {...shared}>{label}</Button>
        ) : (
          <IconButton {...shared} icon={icon} aria-label={label} />
        )}
      </Tooltip>
      {key && (
        <span id={id} hidden>
          {key.spoken}
        </span>
      )}
    </>
  );
}
