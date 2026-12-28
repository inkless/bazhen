import type { Device } from "./devices.ts";
import { wireId } from "./subjects.fixture.ts";

/** The `n`th paired device: a phone last used `n` minutes before noon, which can still get in. */
export const pairedDevice = (n: number, more: Partial<Device> = {}): Device => ({
  id: wireId("dev", n),
  kind: "browser",
  name: `Phone ${n}`,
  origin: "https://bazhen.example.com",
  pairedAt: "2026-12-20T10:00:00.000Z",
  lastSeenAt: `2026-12-25T11:${String(60 - n).padStart(2, "0")}:00.000Z`,
  expiresAt: "2999-01-01T00:00:00.000Z",
  ...more,
});

/** What makes a device the desktop app on another computer, which never expires. */
export const COMPUTER = { kind: "computer", expiresAt: null, origin: null } as const;

export const EXPIRED = { expiresAt: "2026-12-21T10:00:00.000Z" };

/** What the daemon answers the device `thisDevice` that asks for them. */
export const devicesAnswer = (devices: readonly Device[], thisDevice: string | null) => ({
  devices,
  thisDevice,
});
