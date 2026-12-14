import { SegmentedControl } from "./SegmentedControl.tsx";
import { THEMES, useTheme, type Theme, type ThemeStore } from "./theme.ts";

const LABEL: Record<Theme, string> = { system: "System", light: "Light", dark: "Dark" };
const ITEMS = THEMES.map((id) => ({ id, label: LABEL[id] }));

/**
 * This device's theme: the system's, or pinned light or dark. A `store` of its own keeps the
 * device's theme out of it, as a story's must.
 */
export function ThemeSwitch({ store }: { store?: ThemeStore }) {
  const [theme, setTheme] = useTheme(store);
  return (
    <SegmentedControl
      mode="radio"
      label="Theme"
      items={ITEMS}
      selected={theme}
      onSelect={setTheme}
    />
  );
}
