import { request } from "node:http";
import { join } from "node:path";
import { runRoot, setting } from "./env.ts";

/** The runtime the run's daemon makes its terminals on: one Playwright project, named for it. */
export const RUNTIMES = ["holder"] as const;
export type Runtime = (typeof RUNTIMES)[number];

export const isRuntime = (name: string): name is Runtime =>
  (RUNTIMES as readonly string[]).includes(name);

export interface E2eDaemon {
  readonly runtime: Runtime;
  readonly home: string;
  readonly daemonPort: number;
  /** The proof of concept's dev server's port. */
  readonly pocPort: number;
  /** The new web app's dev server's port. */
  readonly appPort: number;
}

export const homeOf = (runtime: Runtime) => join(runRoot(), runtime);

/** What a port is for: the daemon, the proof of concept's dev server, the new app's. */
export type PortKind = "DAEMON" | "POC" | "APP";

export const portVariable = (runtime: Runtime, kind: PortKind) =>
  `BZ_E2E_${runtime.toUpperCase()}_${kind}_PORT`;

function portSetting(name: string): number {
  const value = Number(setting(name));
  if (!Number.isInteger(value) || value <= 0) throw new Error(`${name} is unset`);
  return value;
}

const port = (runtime: Runtime, kind: PortKind) => portSetting(portVariable(runtime, kind));

/** The daemon of `runtime`, as the config chose its home and ports for the run. */
const e2eDaemon = (runtime: Runtime): E2eDaemon => ({
  runtime,
  home: homeOf(runtime),
  daemonPort: port(runtime, "DAEMON"),
  pocPort: port(runtime, "POC"),
  appPort: port(runtime, "APP"),
});

export const e2eDaemons = () => RUNTIMES.map(e2eDaemon);

/**
 * The daemon a spec stops and starts itself, which no other spec uses, so a restart that fails
 * leaves the rest of the run its daemons. The config starts only the new app's dev server beside
 * it, proxying to its port; the spec starts the daemon.
 */
export interface RestartableDaemon {
  readonly runtime: Runtime;
  readonly home: string;
  readonly daemonPort: number;
  readonly appPort: number;
}

/** The settings the config chooses the restartable daemon's ports in. */
export const RESTARTABLE_PORTS = {
  daemon: "BZ_E2E_RESTARTABLE_DAEMON_PORT",
  app: "BZ_E2E_RESTARTABLE_APP_PORT",
} as const;

export const restartableHome = () => join(runRoot(), "restartable");

export const restartableDaemon = (): RestartableDaemon => ({
  runtime: "holder",
  home: restartableHome(),
  daemonPort: portSetting(RESTARTABLE_PORTS.daemon),
  appPort: portSetting(RESTARTABLE_PORTS.app),
});

/** The proof of concept's page, which its own dev server serves. */
export const pocOrigin = (daemon: E2eDaemon) => `http://127.0.0.1:${daemon.pocPort}`;

/** The new web app's page, which its own dev server serves beside the proof of concept's. */
export const appOrigin = (daemon: { readonly appPort: number }) =>
  `http://127.0.0.1:${daemon.appPort}`;

const socketOf = (home: string) => join(home, "run", "bazhen.sock");

/** One request to the daemon at `home` over its socket, as the CLI makes it; answers the JSON body. */
export function socketCall(
  home: string,
  method: string,
  path: string,
  body?: object,
): Promise<unknown> {
  return new Promise((resolve, reject) => {
    const req = request(
      {
        socketPath: socketOf(home),
        method,
        path,
        headers: { "content-type": "application/json" },
      },
      (res) => {
        let text = "";
        res.on("data", (d: Buffer) => (text += d.toString()));
        res.on("end", () => {
          if ((res.statusCode ?? 0) >= 400) reject(new Error(`${path}: ${res.statusCode} ${text}`));
          else resolve(JSON.parse(text));
        });
      },
    );
    req.on("error", reject);
    req.end(body === undefined ? undefined : JSON.stringify(body));
  });
}

/** The id of the Claude Code session the agent at `home` is on, as the daemon's state says. */
export async function sessionOf(home: string, agentId: string): Promise<string> {
  const agents: unknown = Reflect.get(Object(await socketCall(home, "GET", "/v1/state")), "agents");
  const agent: unknown = Array.isArray(agents)
    ? agents.find((a: unknown) => Reflect.get(Object(a), "id") === agentId)
    : undefined;
  const id: unknown = Reflect.get(Object(Reflect.get(Object(agent), "externalRef")), "id");
  if (typeof id !== "string") throw new Error(`the daemon names no session for ${agentId}`);
  return id;
}

/** An agent the daemon would take a close for now, at the generation it has for it. */
export interface ClosableAgent {
  readonly id: string;
  readonly generation: unknown;
}

/** The agents the daemon at `home` would take a close for now. */
export async function closableAgents(home: string): Promise<ClosableAgent[]> {
  const agents: unknown = Reflect.get(Object(await socketCall(home, "GET", "/v1/state")), "agents");
  return (Array.isArray(agents) ? agents : []).flatMap((agent: unknown) => {
    const commands: unknown = Reflect.get(Object(agent), "commands");
    if (!Array.isArray(commands) || !commands.includes("close")) return [];
    const id = String(Reflect.get(Object(agent), "id"));
    return [{ id, generation: Reflect.get(Object(agent), "generation") }];
  });
}

/**
 * Closes `agents` on the daemon at `home`, with their linked shells whatever runs in those, and
 * throws once all have been tried if any close was refused. Each is a real Claude Code, and a run
 * that left them open would end at its memory cap.
 */
export async function closeAgents(home: string, agents: readonly ClosableAgent[]): Promise<void> {
  const failed = (
    await Promise.allSettled(
      agents.map(({ id, generation }) =>
        socketCall(home, "POST", `/v1/agents/${id}/close`, {
          idempotencyKey: crypto.randomUUID(),
          generation,
          confirmBusy: true,
        }),
      ),
    )
  ).flatMap((r) => (r.status === "rejected" ? [r.reason] : []));
  if (failed.length > 0) throw new AggregateError(failed, `${failed.length} agent(s) didn't close`);
}
