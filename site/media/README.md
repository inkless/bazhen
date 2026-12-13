# Screenshots

These are previews of the interface, rendered from a design mockup filled with made-up projects,
tasks and agents. None of it is a real session.

Each one was rendered headless in Chromium with Playwright: desktop and iPad shots 1440 px wide,
phone shots at 390 × 844 CSS px and 2× scale (780 px wide). They were saved as PNG and converted
to WebP at quality 82.

| File                         | Shows                                                                               |
| ---------------------------- | ----------------------------------------------------------------------------------- |
| `desktop-terminal-dark.webp` | The interface on a desktop, in dark: the waiting list, one agent's screen, its task |
| `phone-needs-you-dark.webp`  | The phone's list of things waiting on you, in dark                                  |
| `desktop-needs-you.webp`     | The desktop's list of things waiting on you                                         |
| `desktop-tasks.webp`         | A project's tasks and the agents working them                                       |
| `ipad-terminal.webp`         | One agent's screen on an iPad                                                       |
| `phone-terminal.webp`        | One agent's screen on a phone                                                       |

Keep the six together under 700 KB, and the two the page loads first (the hero's) under 250 KB:
`scripts/site.medium.test.ts` checks both.
