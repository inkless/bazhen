// What the web imports: the zod and the constants `cargo xtask schema` writes from the Rust
// protocol, and the few helpers written by hand beside it.
// The TypeScript daemon still reads index.ts.

export * from "./gen/protocol.ts";
export * from "./gen/constants.ts";

/** The ranges of code points the holder's terminal gives no cell and two; any other takes one. */
export { default as HOLDER_CELLS } from "../widths/cells.json" with { type: "json" };
export { chordCases, type ChordCase } from "./chords.ts";
export { nameBase } from "./agent-name.ts";
export { withoutEventReports } from "./input.ts";
export { parseJson } from "./json.ts";
export {
  ViewApplyError,
  ViewBodyError,
  agentLabelCases,
  applyView,
  readViewBody,
  viewApplyCases,
  viewReadCases,
  type AgentLabelCase,
  type ViewApplyCase,
  type ViewApplyRule,
  type ViewBodyRule,
  type ViewReadCases,
} from "./views.ts";
