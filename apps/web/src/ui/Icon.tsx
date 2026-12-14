import { ICONS, type IconName } from "./icons.generated.tsx";

export type IconProps = {
  name: IconName;
  size?: "sm" | "md";
  /** What the icon says when nothing beside it does; without one it is decoration. */
  label?: string;
};

/**
 * Every icon: Lucide's, from `design/icons/` through `icons.generated.tsx`, drawn in the text's
 * colour. Without a `label` it is hidden from assistive technology.
 */
export function Icon({ name, size = "md", label }: IconProps) {
  const labelled =
    label === undefined ? { "aria-hidden": true } : { role: "img", "aria-label": label };
  return (
    <svg
      {...labelled}
      className={`icon icon-${size}`}
      focusable="false"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      {ICONS[name]}
    </svg>
  );
}
