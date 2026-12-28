# Screenshots

These are screens of the real app, with made-up projects, tasks and agents. The agents are the real
Claude Code, Codex and opencode, answered by a stand-in for the model that follows a script.

They were taken in Chromium with Playwright, in a throwaway container, at 2× scale: desktop shots at
1440 × 900 CSS px, the tablet at 1194 × 834 and the phone at 390 × 844. Desktop and tablet shots were
scaled to 1440 px wide, and all of them saved as WebP at quality 82.

| File                         | Shows                                                   |
| ---------------------------- | ------------------------------------------------------- |
| `desktop-terminal-dark.webp` | A project's agents and a Codex agent's screen, in dark  |
| `phone-needs-you-dark.webp`  | The phone's list of things waiting on you, in dark      |
| `desktop-needs-you.webp`     | The desktop's list of things waiting on you             |
| `desktop-tasks.webp`         | A project's tasks and the agents working on them        |
| `ipad-terminal.webp`         | One agent's screen on a tablet, asking to run a command |
| `phone-terminal.webp`        | The same agent's screen on a phone                      |

Keep the six together under 700 KB, and the two the page loads first (the hero's) under 250 KB:
`scripts/site.medium.test.ts` checks both.
