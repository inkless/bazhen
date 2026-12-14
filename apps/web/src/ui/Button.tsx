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

/** The icons whose blank label has been reported, so each is reported once. */
const reported = new Set<IconName>();

/**
 * A button that is an icon alone, square at a control's height. A blank label would leave it with
 * no name, so it falls back to the icon's name and reports the mistake.
 */
export function IconButton({ variant = "quiet", icon, ...props }: IconButtonProps) {
  let name = props["aria-label"];
  if (name.trim() === "") {
    name = icon;
    if (!reported.has(icon)) {
      reported.add(icon);
      console.error(`IconButton "${icon}" was given a blank label; it is named "${icon}" instead`);
    }
  }
  return (
    <AriaButton {...props} aria-label={name} className={`button button-${variant} icon-button`}>
      <Icon name={icon} size="md" />
    </AriaButton>
  );
}
