import { ToggleButton, ToggleButtonGroup } from "react-aria-components";
import { THEMES, useTheme, type Theme, type ThemeStore } from "./theme.ts";

const LABEL: Record<Theme, string> = { system: "System", light: "Light", dark: "Dark" };

/**
 * This device's theme: the system's, or pinned light or dark. A `store` of its own keeps the
 * device's theme out of it, as a story's must.
 */
export function ThemeSwitch({ store }: { store?: ThemeStore }) {
  const [theme, setTheme] = useTheme(store);
  return (
    <ToggleButtonGroup
      aria-label="Theme"
      className="segmented"
      selectionMode="single"
      disallowEmptySelection
      selectedKeys={[theme]}
      onSelectionChange={(keys) => {
        const next = THEMES.find((t) => keys.has(t));
        if (next !== undefined) setTheme(next);
      }}
    >
      {THEMES.map((t) => (
        <ToggleButton key={t} id={t} className="segment">
          {LABEL[t]}
        </ToggleButton>
      ))}
    </ToggleButtonGroup>
  );
}
