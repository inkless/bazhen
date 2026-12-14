import type { ReactNode, Ref } from "react";
import { Button as AriaButton, type ButtonProps as AriaButtonProps } from "react-aria-components";
import { Icon } from "./Icon.tsx";
import type { IconName } from "./icons.generated.tsx";

type Shared = Omit<AriaButtonProps, "className" | "style" | "children"> & {
  ref?: Ref<HTMLButtonElement>;
};

export type ButtonProps = Shared & {
  variant?: "primary" | "secondary" | "quiet" | "link";
  /** Drawn before the label, which names the button: the icon says nothing of its own. */
  icon?: IconName;
  children: ReactNode;
};

/** Every action button. Press handling is React Aria's: one press for mouse, touch, pen and keys. */
export function Button({ variant = "secondary", icon, children, ...props }: ButtonProps) {
  return (
    <AriaButton {...props} className={`button button-${variant}`}>
      {icon !== undefined && <Icon name={icon} size="sm" />}
      {children}
    </AriaButton>
  );
}

export type IconButtonProps = Omit<Shared, "aria-label"> & {
  variant?: "secondary" | "quiet";
  icon: IconName;
  /** Its only name: nothing on screen says what it does. */
  "aria-label": string;
};

/**
 * A button that is an icon alone, square at a control's height. A blank label is refused, as it
 * would leave the button with no name at all.
 */
export function IconButton({ variant = "quiet", icon, ...props }: IconButtonProps) {
  if (props["aria-label"].trim() === "") {
    throw new Error(`IconButton "${icon}" needs a label that names it, not a blank one`);
  }
  return (
    <AriaButton {...props} className={`button button-${variant} icon-button`}>
      <Icon name={icon} size="md" />
    </AriaButton>
  );
}
