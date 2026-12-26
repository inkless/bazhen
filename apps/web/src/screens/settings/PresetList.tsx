import { StatusChip } from "@bazhen/web-ui/StatusChip.tsx";
import { RouteLink } from "../../shell/router.tsx";
import { usePresets } from "../../subjects/presets.ts";
import { PresetIcon } from "../fleet/PresetIcon.tsx";
import { failureOf } from "../needs-you/NeedRowView.tsx";
import "./preset-list.css";
import "./programs.css";

/** What an agent can be started as, each with the way to read what it is told. */
export function PresetList() {
  const { read } = usePresets(true);
  if (read.status === "loading") return null;
  return (
    <section className="programs" aria-labelledby="presets-heading">
      <h2 id="presets-heading">Presets</h2>
      <p>What an agent can be started as. Open one to read what it is told.</p>
      {read.status === "failed" ? (
        <p role="alert" className="settings-problem">
          Couldn't read the presets: {failureOf(read.error)}
        </p>
      ) : (
        <ul className="preset-list">
          {read.presets.map((preset) => (
            <li key={preset.key}>
              <PresetIcon preset={preset} />
              <span className="preset-list-words">
                <span className="preset-list-title">
                  {preset.title}
                  {preset.source === "user" && <StatusChip tone="accent" label="Your file" />}
                </span>
                <span className="preset-list-description">{preset.description}</span>
              </span>
              <RouteLink
                to={{ name: "presets", show: { of: "preset", key: preset.key } }}
                className="preset-list-read"
                label={`Read ${preset.title}`}
              >
                Read
              </RouteLink>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
