import { appOrigin, e2eDaemons } from "./daemons.ts";
import { keepKey, pairKey } from "./pairing.ts";

// Every browser must pair (foundation-design §9.2). Each project's specs share one key, paired with
// its own daemon; connection.spec.ts pairs a browser of its own through the page.
export default async function setup(): Promise<void> {
  for (const daemon of e2eDaemons()) {
    await keepKey(daemon.home, await pairKey(daemon.home, appOrigin(daemon), "e2e"));
  }
}
