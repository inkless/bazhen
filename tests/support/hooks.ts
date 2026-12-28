// Hooks posted as an agent's own hook client posts them: on the daemon's Unix socket, with the
// agent's token, for tests whose agents never reach a model.

import { readdirSync, readFileSync, statSync } from "node:fs";
import { request } from "node:http";
import { join } from "node:path";
import { HOOK_PROTOCOL_VERSION } from "@bazhen/protocol/web";

/** What the daemon answered a hook with: the hook's stdout, as its client would write it. */
export interface HookAnswer {
  readonly exitCode: number;
  readonly stdout: string;
}

/**
 * Posts Claude Code's hook `event` with `payload` for `agentId` to the daemon at `home`, and
 * answers once the daemon replies, which for a held hook is once it is answered. `signal` drops
 * the request, as a hook client that exits does.
 */
export function postHook(
  home: string,
  agentId: string,
  event: string,
  payload: object,
  signal?: AbortSignal,
): Promise<HookAnswer> {
  const body = JSON.stringify({
    protocolVersion: HOOK_PROTOCOL_VERSION,
    agentId,
    event,
    pid: process.pid,
    ppid: process.pid,
    payload,
  });
  return new Promise((resolve, reject) => {
    const req = request(
      {
        socketPath: join(home, "run", "bazhen.sock"),
        method: "POST",
        path: "/v1/hooks",
        headers: { "bazhen-agent-token": agentToken(home, agentId) },
        signal,
      },
      (res) => {
        const chunks: Buffer[] = [];
        res.on("data", (chunk: Buffer) => chunks.push(chunk));
        res.on("error", reject);
        res.on("end", () => {
          const bytes = Buffer.concat(chunks);
          const stdoutBytes = Number(res.headers["bazhen-stdout-bytes"] ?? bytes.length);
          resolve({
            exitCode: Number(res.headers["bazhen-exit-code"] ?? 0),
            stdout: bytes.subarray(0, stdoutBytes).toString(),
          });
        });
      },
    );
    req.on("error", reject);
    req.end(body);
  });
}

/** The token of the agent's latest start, as its environment's file holds it. */
export function agentToken(home: string, agentId: string): string {
  const dir = join(home, "run", "agents");
  const files = readdirSync(dir)
    .filter((name) => name.startsWith(`${agentId}.`) && name.endsWith(".token"))
    .map((name) => join(dir, name));
  const latest = files.toSorted((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs)[0];
  if (latest === undefined) throw new Error(`no token file for ${agentId} in ${dir}`);
  return readFileSync(latest, "utf8");
}
