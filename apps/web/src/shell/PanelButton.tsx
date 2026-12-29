import { Button, IconButton } from "@bazhen/web-ui/Button.tsx";
import { chordLabel } from "@bazhen/web-ui/chord.ts";
import type { IconName } from "@bazhen/web-ui/icons.generated.tsx";
import { canonical, isApple } from "@bazhen/web-ui/keys.ts";
import { Tooltip } from "@bazhen/web-ui/Tooltip.tsx";
import { type ReactNode, type Ref, useId } from "react";
import { useHintFor } from "./keys/hint.ts";
import type { AppAction } from "./keys/table.ts";

export interface PanelButtonProps {
  /** What the panel is called. */
  readonly panel: string;
  readonly icon: IconName;
  /** The words beside the icon; without them it is drawn alone, with the panel's name for a reader. */
  readonly label?: ReactNode;
  readonly isOpen: boolean;
  /** Shows or hides it, as its key does. */
  readonly onToggle: () => void;
  /** What its key does, where it can have one. */
  readonly action?: AppAction | undefined;
  readonly ref?: Ref<HTMLButtonElement> | undefined;
}

/** The hint of a button that `does` what `action`'s key does: its tooltip, and the key for a reader. */
export function useKeyHint(does: string, action: AppAction | undefined) {
  const id = useId();
  const hintFor = useHintFor();
  const kbd = action && hintFor(action).kbd;
  const isKey = kbd !== undefined && canonical(kbd, "app") !== null;
  const key = isKey ? chordLabel(kbd, isApple(navigator.userAgent)) : undefined;
  return {
    text: key ? `${does} (${key.shown})` : does,
    described: key ? { "aria-describedby": id } : {},
    spoken: key && (
      <span id={id} hidden>
        {key.spoken}
      </span>
    ),
  };
}

/**
 * Shows and hides a panel: pressed while it is open, with its key in its tooltip. A press leaves
 * focus where it was, so someone typing in a terminal goes on.
 */
export function PanelButton({
  panel,
  label,
  icon,
  isOpen,
  onToggle,
  action,
  ref,
}: PanelButtonProps) {
  const { text, described, spoken } = useKeyHint(`${isOpen ? "Hide" : "Show"} ${panel}`, action);
  const shared = {
    ...(ref !== undefined && { ref }),
    onPress: onToggle,
    preventFocusOnPress: true,
    "aria-pressed": isOpen,
    ...described,
  };
  return (
    <>
      <Tooltip text={text} placement="bottom">
        {label === undefined ? (
          <IconButton {...shared} icon={icon} aria-label={panel} />
        ) : (
          <Button {...shared} variant="quiet" icon={icon}>
            {label}
          </Button>
        )}
      </Tooltip>
      {spoken}
    </>
  );
}

export type HidePanelProps = {
  panel: string;
  /** What its key does, where it can have one. */
  action?: AppAction | undefined;
  onHide: () => void;
};

/** The × in a panel's own head, which hides it as its button does. */
export function HidePanel({ panel, action, onHide }: HidePanelProps) {
  const { text, described, spoken } = useKeyHint(`Hide ${panel}`, action);
  return (
    <>
      <Tooltip text={text}>
        <IconButton
          {...described}
          size="sm"
          icon="x"
          aria-label={`Hide ${panel}`}
          onPress={onHide}
        />
      </Tooltip>
      {spoken}
    </>
  );
}
