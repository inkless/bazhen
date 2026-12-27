import { SegmentedControl } from "./SegmentedControl.tsx";
import { THEMES, useTheme, type Theme, type ThemeStore } from "./theme.ts";

const LABEL: Record<Theme, string> = { system: "System", light: "Light", dark: "Dark" };
const ITEMS = THEMES.map((id) => ({ id, label: LABEL[id] }));

/**
 * A theme store's choice: the system's, or pinned light or dark. The app passes its own
 * store; a story passes one that keeps the app's theme out of it. `describedBy` is the id of what it
 * says of itself.
 */
export function ThemeSwitch({
  store,
  describedBy,
}: {
  readonly store: ThemeStore;
  readonly describedBy?: string;
}) {
  const [theme, setTheme] = useTheme(store);
  return (
    <SegmentedControl
      mode="radio"
      label="Theme"
      {...(describedBy === undefined ? {} : { describedBy })}
      items={ITEMS}
      selected={theme}
      onSelect={setTheme}
    />
  );
}
