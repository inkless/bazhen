import { join } from "node:path";

/** What the socket's place depends on. */
export interface Place {
  readonly platform: NodeJS.Platform;
  /** `XDG_RUNTIME_DIR`. */
  readonly runtimeDir: string | undefined;
  readonly tmp: string;
  readonly uid: number;
}

/** The default socket of this person's Bazhen, as `crates/bazhen-client/src/paths.rs` places it. */
export function socketPath({ platform, runtimeDir, tmp, uid }: Place): string {
  if (platform === "darwin") return join(tmp, "bazhen", "bazhen.sock");
  const own = runtimeDir?.startsWith("/") === true;
  return join(own ? join(runtimeDir, "bazhen") : `/tmp/bazhen-${uid}`, "bazhen.sock");
}
