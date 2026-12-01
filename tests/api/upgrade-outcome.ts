import type { IncomingMessage } from "node:http";
import { WebSocket } from "ws";
import { ErrorResponse } from "@bazhen/protocol/web";

/**
 * The status a refused upgrade got, and the message its body gave: the JSON's `message`, else the
 * body as it came, or null for a body as empty as `refuse_upgrade` sends.
 */
export const refusal = (res: IncomingMessage) =>
  new Promise<{ status: number | undefined; message: string | null }>((resolve, reject) => {
    let body = "";
    res.on("data", (chunk: Buffer) => (body += chunk.toString("utf8")));
    res.on("error", reject);
    res.on("end", () => resolve({ status: res.statusCode, message: messageOf(body) }));
  });

function messageOf(body: string): string | null {
  if (body === "") return null;
  try {
    const parsed = ErrorResponse.safeParse(JSON.parse(body));
    return parsed.success ? parsed.data.message : body;
  } catch {
    return body;
  }
}

/** How an upgrade to `url` went: "open", or the status and message it was refused with. */
export const outcome = (url: string, headers: Record<string, string> = {}) =>
  new Promise((resolve, reject) => {
    const ws = new WebSocket(url, { headers });
    ws.once("open", () => {
      resolve("open");
      ws.close();
    });
    ws.once("unexpected-response", (_q, res) => {
      refusal(res).then(({ status, message }) => resolve([status, message]), reject);
    });
    ws.once("error", reject);
  });
