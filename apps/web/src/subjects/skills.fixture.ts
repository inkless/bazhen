import type { ListedSkill, SkillResponse, SkillsResponse } from "@bazhen/protocol/web";

const FOLDER = "/home/ada/.config/bazhen/skills";

/** The skill `name`, as the daemon lists it. */
export const listedSkill = (name: string, description = `Use for a ${name}.`): ListedSkill => ({
  name,
  description,
  folder: `${FOLDER}/${name}`,
});

/** What the daemon answers the read of all skills with: none, or what `over` makes of it. */
export const skillsAnswer = (over: Partial<SkillsResponse> = {}): SkillsResponse => ({
  skills: [],
  problems: [],
  refused: [],
  folder: FOLDER,
  ...over,
});

export const RELEASE_NOTE = listedSkill(
  "release-note",
  "Write a release note. Use when a version is about to go out.",
);

/** What the daemon answers the read of that one with. */
export const RELEASE_NOTE_WHOLE: SkillResponse = {
  ...RELEASE_NOTE,
  text: `---
name: release-note
description: ${RELEASE_NOTE.description}
---

Read what changed since the last version. Write a line for each change a user would notice, the most
useful first.

- Leave out what only the code's authors would see.
- Begin from the template in \`template.md\`.
`,
};
