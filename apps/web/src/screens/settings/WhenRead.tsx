import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { type ReactNode, useEffect, useState } from "react";
import { useAppComputers } from "../../host/hooks.ts";
import { useComputers } from "../../subjects/computers.ts";
import { useConfigFile } from "../../subjects/config.ts";
import { useConnection } from "../../subjects/connection.ts";
import type { ReadDevices } from "../../subjects/devices.ts";
import { useKeys } from "../../subjects/keys.ts";
import { useNeedsYou } from "../../subjects/needs-you.ts";
import type { usePresets } from "../../subjects/presets.ts";
import { usePrograms } from "../../subjects/programs.ts";
import { useProjectRows } from "../../subjects/projects.ts";
import type { ReadSpending } from "../../subjects/spending.ts";

/** How long the page waits for a read that doesn't come, before it is drawn without it. */
const MOST_MS = 2_000;

interface WhenReadProps {
  readonly devices: ReadDevices;
  readonly presets: ReturnType<typeof usePresets>["read"];
  readonly spending: ReadSpending;
  /** The parts of the page, each drawn as nothing while its own read is to come. */
  readonly children: ReactNode;
}

/**
 * The parts of Settings, drawn together once each is read or can't be, as one that came in by itself
 * would push down what the person is about to press. Every read is of what the daemon holds or of a
 * small file: what another computer or a program must answer first gets a line of its own instead.
 */
export function WhenRead({ devices, presets, spending, children }: WhenReadProps) {
  const views = [
    useConfigFile(),
    useProjectRows(),
    usePrograms(),
    useNeedsYou(0),
    useComputers(),
    useKeys(),
  ];
  const inApp = useAppComputers();
  const { link } = useConnection();
  /** Once drawn it stays, whatever is read again. */
  const [isDrawn, setDrawn] = useState(false);
  useEffect(() => {
    const due = setTimeout(() => setDrawn(true), MOST_MS);
    return () => clearTimeout(due);
  }, []);
  const isRead =
    views.every(({ status }) => status !== "loading") &&
    presets.status !== "loading" &&
    (devices.devices !== null || devices.failed !== null) &&
    (inApp === null || inApp.now !== null) &&
    (spending.spending !== null || spending.failed !== null);
  const canBeRead = link === "connecting" || link === "up";
  if (!isDrawn && (isRead || !canBeRead)) setDrawn(true);
  return isDrawn ? children : <Skeleton label="Loading the settings" />;
}
