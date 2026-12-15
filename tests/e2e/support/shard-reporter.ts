import type { FullConfig, FullResult, Reporter, Suite } from "@playwright/test/reporter";
import { emptyShard } from "../../../scripts/e2e-shards.ts";

/** Fails a shard that was dealt no tests, saying so: `emptyShard` decides. */
export default class EmptyShardFails implements Reporter {
  private why: string | undefined;

  onBegin(config: FullConfig, suite: Suite): void {
    this.why = emptyShard(config.shard, suite.allTests().length);
  }

  onEnd(): Promise<{ status: FullResult["status"] } | undefined> {
    if (this.why === undefined) return Promise.resolve(undefined);
    console.error(this.why);
    return Promise.resolve({ status: "failed" });
  }
}
