import { SegmentedControl } from "./SegmentedControl.tsx";
import { THEMES, useTheme, type Theme, type ThemeStore } from "./theme.ts";

const LABEL: Record<Theme, string> = { system: "System", light: "Light", dark: "Dark" };
const ITEMS = THEMES.map((id) => ({ id, label: LABEL[id] }));

/**
 * A theme store's choice: the system's, or pinned light or dark. The app passes the device's
 * store; a story passes one of its own, which keeps the device's theme out of it.
 */
export function ThemeSwitch({ store }: { store: ThemeStore }) {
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
