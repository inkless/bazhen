import { request } from "node:http";

/** How long the other side has to take this app off its list. */
const PATIENCE_MS = 5_000;
/** The most of an answer that is read: far past a list of devices. */
export const ANSWER_MAX = 262_144;

/** What `origin` answers with, where that is a yes. It goes nowhere else, whatever is answered. */
const ask = (origin: string, path: string, method: "GET" | "POST", pass: string) =>
  new Promise<string>((resolve, reject) => {
    const asked = request(`${origin}${path}`, {
      method,
      headers: { authorization: `Bearer ${pass}`, "content-type": "application/json" },
      agent: false,
      signal: AbortSignal.timeout(PATIENCE_MS),
    });
    asked.on("error", reject);
    asked.on("response", (answer) => {
      const parts: Buffer[] = [];
      let size = 0;
      answer.on("error", reject);
      answer.on("data", (part: Buffer) => {
        size += part.length;
        if (size > ANSWER_MAX) answer.destroy(new Error("the answer is too long"));
        else parts.push(part);
      });
      answer.on("end", () => {
        if (answer.statusCode === 200) resolve(Buffer.concat(parts).toString());
        else reject(new Error(`the answer is ${answer.statusCode}`));
      });
    });
    asked.end(method === "POST" ? "{}" : undefined);
  });

/** Has the Bazhen at `origin`, which let this app in with `pass`, let it in no more. */
export async function leave(origin: string, pass: string): Promise<void> {
  const said: unknown = JSON.parse(await ask(origin, "/v1/devices", "GET", pass));
  const id: unknown = typeof said === "object" && said !== null && Reflect.get(said, "thisDevice");
  if (typeof id !== "string") throw new Error("the answer names no device");
  await ask(origin, `/v1/devices/${encodeURIComponent(id)}/revoke`, "POST", pass);
}
