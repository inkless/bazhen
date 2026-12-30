import { StatusChip } from "@bazhen/web-ui/StatusChip.tsx";
import { PageLink } from "../../shell/PageMessage.tsx";
import type { usePresets } from "../../subjects/presets.ts";
import { PresetIcon } from "../fleet/PresetIcon.tsx";
import { failureOf } from "../needs-you/NeedRowView.tsx";
import { DocsLink } from "../presets/WhichFile.tsx";
import "./preset-list.css";
import "./parts.css";

/** What is told besides the presets, and the person's file for each. */
const FOR_ALL = [
  {
    of: "plain",
    title: "Plain",
    says: "No preset: only a few words about Bazhen.",
    file: "prompts/plain.md",
  },
  { of: "own", title: "All agents", says: "What you tell every agent.", file: "AGENTS.md" },
] as const;

/**
 * What agents are told: each preset, a Plain agent's few words, and the person's own words for all,
 * each with the way to read it.
 */
export function PresetList({ read }: Pick<ReturnType<typeof usePresets>, "read">) {
  if (read.status === "loading") return null;
  return (
    <section className="settings-part" aria-labelledby="presets-heading">
      <h2 id="presets-heading">What agents are told</h2>
      <p>
        Open one to read it, and to see which file changes it.{" "}
        <DocsLink page="presets.md">More in the docs</DocsLink>
      </p>
      {read.status === "failed" ? (
        <p role="alert" className="settings-problem">
          Couldn't read the presets: {failureOf(read.error)}
        </p>
      ) : (
        <ul className="preset-list">
          {read.presets.map((preset) => (
            <li key={preset.key}>
              <span className="preset-list-icon">
                <PresetIcon preset={preset} />
              </span>
              <span className="preset-list-words">
                <span className="preset-list-title">
                  {preset.title}
                  {preset.source === "user" && <StatusChip tone="accent" label="Your file" />}
                </span>
                <span className="preset-list-description">{preset.description}</span>
              </span>
              <PageLink
                to={{ name: "presets", show: { of: "preset", key: preset.key } }}
                label={`Read ${preset.title}`}
              >
                Read
              </PageLink>
            </li>
          ))}
          {FOR_ALL.map(({ of, title, says, file }) => (
            <li key={of}>
              <span className="preset-list-icon" />
              <span className="preset-list-words">
                <span className="preset-list-title">
                  {title}
                  {read.files.includes(file) && <StatusChip tone="accent" label="Your file" />}
                </span>
                <span className="preset-list-description">{says}</span>
              </span>
              <PageLink to={{ name: "presets", show: { of } }} label={`Read ${title}`}>
                Read
              </PageLink>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
