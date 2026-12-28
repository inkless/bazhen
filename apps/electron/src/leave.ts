import { ask } from "./ask.ts";

/** Has the Bazhen at `origin`, which let this app in with `pass`, let it in no more. */
export async function leave(origin: string, pass: string): Promise<void> {
  const said: unknown = JSON.parse(await ask(origin, "/v1/devices", "GET", pass));
  const id: unknown = typeof said === "object" && said !== null && Reflect.get(said, "thisDevice");
  if (typeof id !== "string") throw new Error("the answer names no device");
  await ask(origin, `/v1/devices/${encodeURIComponent(id)}/revoke`, "POST", pass);
}
