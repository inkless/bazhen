import { StatusChip } from "@bazhen/web-ui/StatusChip.tsx";
import { PageLink } from "../../shell/PageMessage.tsx";
import type { usePresets } from "../../subjects/presets.ts";
import { PresetIcon } from "../fleet/PresetIcon.tsx";
import { failureOf } from "../needs-you/NeedRowView.tsx";
import { DocsLink } from "../presets/WhichFile.tsx";
import "./preset-list.css";
import "./programs.css";

/** What agents are told: each preset, and the person's own words for all, with the way to read it. */
export function PresetList({ read }: Pick<ReturnType<typeof usePresets>, "read">) {
  if (read.status === "loading") return null;
  return (
    <section className="programs" aria-labelledby="presets-heading">
      <h2 id="presets-heading">What agents are told</h2>
      <p>
        By the preset each is started as. Open one to read it, and to see which file changes it.{" "}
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
          <li>
            <span className="preset-list-icon" />
            <span className="preset-list-words">
              <span className="preset-list-title">
                All agents
                {read.files.includes("AGENTS.md") && <StatusChip tone="accent" label="Your file" />}
              </span>
              <span className="preset-list-description">
                Your own words for every agent but a Plain one.
              </span>
            </span>
            <PageLink to={{ name: "presets", show: { of: "own" } }} label="Read All agents">
              Read
            </PageLink>
          </li>
        </ul>
      )}
    </section>
  );
}
