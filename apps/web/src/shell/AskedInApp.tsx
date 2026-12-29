import { useEffect } from "react";
import { useAppComputers } from "../host/hooks.ts";
import { navigate } from "./router.tsx";

/** Goes to Settings, which has the dialog, once the person asks in the desktop app's strip for one. */
export function AskedInApp() {
  const asked = useAppComputers()?.asked ?? null;
  useEffect(() => {
    if (asked !== null) navigate({ name: "settings" });
  }, [asked]);
  return null;
}
