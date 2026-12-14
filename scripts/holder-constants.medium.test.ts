// The holder codec's limits and codes against the constants.json `cargo xtask schema` writes for the
// current version from bazhen-holder-proto, so the TypeScript peer and the Rust one keep the same.
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import {
  HOLDER_ERROR_CODES,
  HOLDER_MAX_COLS,
  HOLDER_MAX_HISTORY_LINES,
  HOLDER_MAX_REPLY_BYTES,
  HOLDER_MAX_REQUEST_BYTES,
  HOLDER_MAX_ROWS,
  HOLDER_PROTOCOL_VERSION,
  HOLDER_REPLY_CODES,
  HOLDER_REQUEST_CODES,
  HOLDER_RESERVED_ENV_NAMES,
  HOLDER_RESERVED_TAG_NAMES,
  HOLDER_TAG_NAME_MAX_BYTES,
  HOLDER_TAG_VALUE_MAX_BYTES,
  HOLDER_VERSION_MAX_BYTES,
  HolderSpawnSpec,
} from "../packages/protocol/src/holder.ts";
import { TERMINAL_COLOURS } from "../packages/protocol/src/gen/constants.ts";

const constants = new URL(
  `../packages/protocol/fixtures/holder/${HOLDER_PROTOCOL_VERSION}/constants.json`,
  import.meta.url,
);

describe("the holder codec", () => {
  it("keeps the limits and codes the current version's constants.json names", () => {
    expect(JSON.parse(readFileSync(constants, "utf8"))).toEqual({
      HOLDER_PROTOCOL_VERSION,
      HOLDER_VERSION_MAX_BYTES,
      HOLDER_TAG_NAME_MAX_BYTES,
      HOLDER_TAG_VALUE_MAX_BYTES,
      HOLDER_RESERVED_TAG_NAMES,
      HOLDER_RESERVED_ENV_NAMES,
      HOLDER_MAX_COLS,
      HOLDER_MAX_ROWS,
      HOLDER_MAX_HISTORY_LINES,
      HOLDER_DEFAULT_HISTORY_LINES: HolderSpawnSpec.shape.historyLines.parse(undefined),
      HOLDER_MAX_REQUEST_BYTES,
      HOLDER_MAX_REPLY_BYTES,
      HOLDER_REQUEST_CODES,
      HOLDER_REPLY_CODES,
      HOLDER_ERROR_CODES,
      HOLDER_THEME_COLOURS: TERMINAL_COLOURS,
    });
  });
});
