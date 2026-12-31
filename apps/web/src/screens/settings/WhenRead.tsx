import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import type { ReactNode } from "react";
import { useAppComputers } from "../../host/hooks.ts";
import { useComputers } from "../../subjects/computers.ts";
import { useConfigFile } from "../../subjects/config.ts";
import type { ReadDevices } from "../../subjects/devices.ts";
import { useKeys } from "../../subjects/keys.ts";
import { useNeedsYou } from "../../subjects/needs-you.ts";
import { usePlugins } from "../../subjects/plugins.ts";
import type { usePresets } from "../../subjects/presets.ts";
import { useProjectRows } from "../../subjects/projects.ts";
import type { useSkills } from "../../subjects/skills.ts";
import { useUpdates } from "../../subjects/updates.ts";
import { useTogether } from "../live.ts";

/** How long the page waits for a read that doesn't come, before it is drawn without it. */
const MOST_MS = 2_000;

interface WhenReadProps {
  readonly devices: ReadDevices;
  readonly presets: ReturnType<typeof usePresets>["read"];
  readonly skills: ReturnType<typeof useSkills>["read"];
  /** The parts of the page, each drawn as nothing while its own read is to come. */
  readonly children: ReactNode;
}

/**
 * The parts of Settings, drawn together once each is read or can't be. Every read is of what the
 * daemon holds or of a small file: what another computer or a program must answer first gets a line
 * of its own instead.
 */
export function WhenRead({ devices, presets, skills, children }: WhenReadProps) {
  const views = [
    useConfigFile(),
    useProjectRows(),
    usePlugins(),
    useNeedsYou(0),
    useComputers(),
    useKeys(),
    useUpdates(),
  ];
  const inApp = useAppComputers();
  const isRead =
    views.every(({ status }) => status !== "loading") &&
    presets.status !== "loading" &&
    skills.status !== "reading" &&
    (devices.devices !== null || devices.failed !== null) &&
    (inApp === null || inApp.now !== null);
  return useTogether(isRead, MOST_MS) ? children : <Skeleton label="Loading the settings" />;
}
