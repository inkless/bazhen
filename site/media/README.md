# Screenshots

These are screens of the real app, with made-up projects, tasks and agents. The agents are the real
Claude Code, Codex and opencode, answered by a stand-in for the model that follows a script.

They were taken with Playwright, in a throwaway container, at 2× scale: desktop shots at 1440 × 900
CSS px, the tablet at 1194 × 834 and the phone at 390 × 844. `desktop-computers.webp` is the window
of the desktop app, with two more Bazhens in the same container in the other computers' place; the
rest are Chromium's. Desktop shots were scaled to 1440 px wide and the tablet to 1194, the two of
Spending are cut to a part of the screen, and all of them saved as WebP at quality 78 to 82.

| File                        | Shows                                                            |
| --------------------------- | ---------------------------------------------------------------- |
| `desktop-agent-dark.webp`   | A project's agents, a lead agent's screen and its task, in dark  |
| `phone-needs-you-dark.webp` | The phone's list of things waiting on you, in dark               |
| `desktop-needs-you.webp`    | The desktop's list of things waiting on you                      |
| `desktop-tasks.webp`        | A project's tasks and the agents working on them                 |
| `desktop-notebook.webp`     | A report an agent wrote, in the Notebook                         |
| `desktop-answers.webp`      | A page an agent made that asks for decisions, and the answers    |
| `desktop-changes.webp`      | What an agent changed, with a comment on a line                  |
| `desktop-spending.webp`     | What the agents spent, by day, project and agent, made up        |
| `phone-spending.webp`       | The same on a phone                                              |
| `desktop-computers.webp`    | The desktop app with three computers, and all projects in a list |
| `tablet-agent.webp`         | An opencode agent's screen on a tablet                           |
| `phone-agent.webp`          | A Claude Code agent's screen on a phone, asking to run a command |

Keep the twelve together under 700 KB, and the two the page loads first (the hero's) under 250 KB:
`scripts/site.medium.test.ts` checks both.
