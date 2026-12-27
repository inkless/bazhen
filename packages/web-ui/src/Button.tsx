import { type ReactNode, type Ref, useContext, useId } from "react";
import {
  Button as AriaButton,
  type ButtonProps as AriaButtonProps,
  ProgressBarContext,
  TooltipTriggerStateContext,
  useSlottedContext,
} from "react-aria-components";
import { canonical, isApple } from "./keys.ts";
import { chordLabel } from "./chord.ts";
import { Icon } from "./Icon.tsx";
import type { IconName } from "./icons.generated.tsx";
import { Kbd } from "./Kbd.tsx";

/** The chords whose hint was drawn in a tooltip's trigger, so each is reported once. */
const hintedInTooltip = new Set<string>();

type Shared = Omit<AriaButtonProps, "className" | "style" | "children"> & {
  ref?: Ref<HTMLButtonElement>;
};

export type ButtonProps = Shared & {
  /** Drawn before the label, which names the button: the icon says nothing of its own. */
  icon?: IconName;
  children: ReactNode;
} & (
    | {
        /**
         * `attention` is the attention tone's fill, the mockup's vermilion; `danger` the
         * danger tone's, for the confirm of an action that ends or discards something.
         */
        variant?: "primary" | "secondary" | "quiet" | "attention" | "danger";
        /** `sm` is `size.control-sm` with a `label-sm` label, for a row's or a card's actions. */
        size?: "md" | "sm";
        /**
         * The key that does the same from anywhere, as key maps write chords, drawn after the
         * label. One an app's key map refuses, as a daemon of another version may serve, leaves
         * the button without it.
         */
        kbd?: string;
      }
    // A link reads as words in a line, which a key hint would break; its underline would cross it.
    | { variant: "link"; size?: never; kbd?: never }
  );

/** Every action button. Press handling is React Aria's: one press for mouse, touch, pen and keys. */
export function Button({
  variant = "secondary",
  size = "md",
  icon,
  kbd,
  children,
  ...props
}: ButtonProps) {
  const hintId = useId();
  const hint = kbd !== undefined && canonical(kbd, "app") !== null ? kbd : undefined;
  const apple = isApple(navigator.userAgent);
  // React Aria provides a tooltip trigger's state to everything inside it, at any depth.
  const inTooltip = useContext(TooltipTriggerStateContext) !== null;
  if (hint !== undefined && inTooltip && !hintedInTooltip.has(hint)) {
    hintedInTooltip.add(hint);
    console.error(
      `A Button with the key hint ${hint} is drawn in a tooltip's trigger: its label is on ` +
        "screen, so the tooltip only repeats it, and the hint's description replaces the tooltip's",
    );
  }
  // The label alone names it. The key describes it, as a menu item's does: React Aria passes no
  // aria-keyshortcuts through, and the drawn chord's words would otherwise join the name.
  const described =
    hint === undefined
      ? {}
      : {
          "aria-describedby": [props["aria-describedby"], hintId]
            .filter((id) => id !== undefined)
            .join(" "),
        };
  const busy = props.isPending === true;
  return (
    <AriaButton
      {...props}
      {...described}
      className={`button button-${variant}${size === "sm" ? " button-sm" : ""}`}
    >
      {icon !== undefined && !busy && <Icon name={icon} size="sm" />}
      <span className="button-label">{children}</span>
      {busy && <Busy inPlaceOfIcon={icon !== undefined} />}
      {hint !== undefined && (
        <>
          <span className="button-kbd" aria-hidden="true">
            <Kbd chord={hint} apple={apple} />
          </span>
          <span id={hintId} hidden>
            {chordLabel(hint, apple).spoken}
          </span>
        </>
      )}
    </AriaButton>
  );
}

/**
 * A busy button's spinner, after the label so the name reads "<label> busy", drawn where the icon
 * was, or over the label when there was none, so the button keeps its width. React Aria announces
 * the name as the button turns busy and back while it has focus, and points an `aria-label`led
 * button's name at this element through the context.
 */
function Busy({ inPlaceOfIcon }: { inPlaceOfIcon: boolean }) {
  const id = useSlottedContext(ProgressBarContext)?.id;
  return (
    <span
      id={id}
      role="progressbar"
      aria-label="busy"
      className={inPlaceOfIcon ? "button-busy" : "button-busy button-busy-over"}
    >
      <Icon name="loader-circle" size="sm" />
    </span>
  );
}

export type IconButtonProps = Omit<Shared, "aria-label" | "isPending"> & {
  variant?: "secondary" | "quiet";
  /** `sm` is `size.control-sm`, for a row or a panel's head. */
  size?: "md" | "sm";
  icon: IconName;
  /** Its only name: nothing on screen says what it does. */
  "aria-label": string;
};

/** The icons whose blank label has been reported, so each is reported once. */
const reported = new Set<IconName>();

/**
 * A button that is an icon alone, square at its size's height. A blank label would leave it with
 * no name, so it falls back to the icon's name and reports the mistake.
 */
export function IconButton({ variant = "quiet", size = "md", icon, ...props }: IconButtonProps) {
  let name = props["aria-label"];
  if (name.trim() === "") {
    name = icon;
    if (!reported.has(icon)) {
      reported.add(icon);
      console.error(`IconButton "${icon}" was given a blank label; it is named "${icon}" instead`);
    }
  }
  return (
    <AriaButton
      {...props}
      aria-label={name}
      className={`button button-${variant}${size === "sm" ? " button-sm" : ""} icon-button`}
    >
      <Icon name={icon} size="md" />
    </AriaButton>
  );
}
