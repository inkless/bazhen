import type { SkillsRefused } from "@bazhen/protocol/web";
import { PageLink } from "../../shell/PageMessage.tsx";
import { fromHome, useHomeFolder } from "../../subjects/projects.ts";
import { failureOf } from "../../subjects/refusal.ts";
import type { useSkills } from "../../subjects/skills.ts";
import { harnessName } from "../agent/agent.ts";
import { DocsLink } from "../presets/WhichFile.tsx";
import "./preset-list.css";
import "./parts.css";

/** Which agents get none, and why. */
const without = ({ harness, launcher, why }: SkillsRefused) =>
  `Agents of ${harnessName(harness)}${launcher === null ? "" : ` through ${launcher}`} don't get them: ${why}.`;

/**
 * The person's skills, each with the way to read it; what in their folder can't be used, and which
 * agents get none.
 */
export function SkillList({ read }: Pick<ReturnType<typeof useSkills>, "read">) {
  const home = useHomeFolder();
  if (read.status === "reading") return null;
  return (
    <section className="settings-part" aria-labelledby="skills-heading">
      <h2 id="skills-heading">Skills</h2>
      <p>
        Texts of yours that an agent reads when a task calls for one.{" "}
        <DocsLink page="skills.md">More in the docs</DocsLink>
      </p>
      {read.status === "failed" ? (
        <p role="alert" className="settings-problem">
          Couldn&apos;t read the skills: {failureOf(read.error)}
        </p>
      ) : (
        <>
          {read.answer.skills.length === 0 ? (
            <p>
              None yet. Each is a folder in <code>{fromHome(read.answer.folder, home)}</code>. Write
              one there, or ask an agent to.
            </p>
          ) : (
            <ul className="preset-list">
              {read.answer.skills.map(({ name, description }) => (
                <li key={name}>
                  <span className="preset-list-words">
                    <span className="preset-list-title">{name}</span>
                    <span className="preset-list-description">{description}</span>
                  </span>
                  <PageLink
                    to={{ name: "presets", show: { of: "skill", name } }}
                    label={`Read ${name}`}
                  >
                    Read
                  </PageLink>
                </li>
              ))}
            </ul>
          )}
          {read.answer.problems.map(({ file, problem }) => (
            <p key={file} className="settings-problem">
              Left out: <code>{file}</code>, {problem}.
            </p>
          ))}
          {read.answer.refused.map((refused) => (
            <p key={`${refused.harness} ${refused.launcher}`} className="settings-problem">
              {without(refused)}
            </p>
          ))}
        </>
      )}
    </section>
  );
}
