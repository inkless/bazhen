# Needs you

Needs you is the one list of everything your agents wait for. For example, an agent wants to run
`git push`: the request shows here, you press Allow, and the agent goes on.

Each item offers only what can be done about it now.

## Permission requests

Press **Allow** or **Deny**, or answer in the agent's terminal, which closes the item too.

- **The agent waits for as long as it takes.** To have the answer become no after a time, set
  `deny_after_minutes` under `[permissions]` in [config.toml](configuration.md). The agent is then told
  that nobody answered. The item says when that will be. The time stops while the computer sleeps, and
  a change of it counts for later requests.
- **Deny with a reason** tells the agent why, in up to 2,000 characters. Claude Code gets it as the
  refusal's own message. Codex has no place for one, so it goes into the agent's turn just before the
  refusal, and shows in its terminal as if typed there. If the agent may not have got it, the request is
  denied all the same, and the item says so and keeps your words. That nobody answered reaches Codex
  the same way, but then the item doesn't say if it may have been missed.
- **Messages wait** while a request is open and the agent is idle. Once it is closed, send the agent
  another message or type in its terminal, and it gets them all.
- **After 20 days** a Claude Code request can be answered in the terminal only (21 at most where the
  daemon restarted meanwhile).
- **If the daemon restarts**, the item closes and a new one opens, with the full time. A Claude Code
  request you then answer in the terminal may stay in the list, or show again, until the agent's turn
  ends, its next prompt, or its time is over. Pressing a button then changes nothing for a tool that
  already ran.

A request from a Codex thread that belongs to no Bazhen agent shows only in the terminal.

A model can answer these for you while you are away: see [The approver](approver.md).

## Questions

| Who asks                               | Where you answer                                                                 |
| -------------------------------------- | -------------------------------------------------------------------------------- |
| An agent, with `bazhen inbox escalate` | In the list: pick an answer it offers, or use your own words, or both, then Send |
| Claude Code (`AskUserQuestion`)        | In the list the same way, or in its terminal, whichever comes first              |
| Codex (`request_user_input`)           | In the list the same way, or in its terminal, whichever comes first              |
| opencode                               | In the list the same way, or on its screen, whichever comes first                |
| An MCP server, through its agent       | In the terminal                                                                  |

Agents are told to ask with `bazhen inbox escalate`, and with their harness's own question tool only while
you are talking with them; never only in their text, where you may not see it. An agent whose own question
is open stands still until you answer, and messages sent to it with Bazhen wait. One that asked with
`escalate` can go on with other work, and your answer wakes it. If it no longer needs one, or you answered
in its terminal, it takes its question back with `bazhen inbox withdraw` and the id that `escalate` printed.

An agent with several decisions for you can put them on a web page in the notebook and ask about that
page. The card then lists what the page asks. **Open the page** shows it with your answers beside it:
pick there, then Send. The card says how many are answered, and closes once all are, whichever agent you
send them to. **Reply** answers all of it in your own words instead, and closes the card too. Where such
a page is open in an agent's Details, **Answer in the notebook** under its name leads there as well.

When one of the three asks several questions at once, they are one item: answer each, then Send. Where
a question takes only the answers it offers, there is no box for your own words.

Some questions of theirs are answered in the terminal only. The list links to it, and shows the
answers offered where it can read them:

- a Codex question for a secret
- one with something the list doesn't show, such as a preview or a long label
- all that an [opencode on another computer](opencode-elsewhere.md) asks, permissions too

Codex 0.166 lets an agent ask only in **Plan mode**, or with
`[features] default_mode_request_user_input = true` in your Codex config, a setting still under
development. Otherwise Codex refuses the question before it reaches Bazhen.

## In an agent's Details

What an agent asks stands at the top of its Details too, beside its terminal, all of it with the same
buttons. What you answer in one place is gone in the other, and what you have written but not sent is in
both. Details doesn't open by itself for it, and shows none while a file is open there.

## By keyboard

These keys are for the page Needs you. In an agent's Details the letters and numbers belong to the
terminal beside it. There ⌘Enter and Ctrl+Enter send your answer, Tab goes through the page as anywhere,
and Enter presses the button it is on.

Every item can be answered without a mouse. The buttons show their keys, and the answers their numbers.

| Key                                                   | What it does                                                                                                                                                       |
| ----------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| ↓ ↑, or J K                                           | Goes through an item's answers and buttons, and on to the next item. J and K pass a text box                                                                       |
| Tab, Shift+Tab                                        | The next item, or the one before; from the last to the first, and back                                                                                             |
| Enter                                                 | Presses the button the cursor is on. On an answer it picks it and sends; with several questions it goes to the next, and where you can tick more than one it ticks |
| 1 to 9                                                | Picks that answer, or ticks it. It sends nothing. The number after the last goes to the box                                                                        |
| R                                                     | Goes to the box for your own words, or for why you deny                                                                                                            |
| ⌘Enter on a Mac, iPad or iPhone, Ctrl+Enter elsewhere | Sends what you picked and wrote, or goes to the question that has no answer yet                                                                                    |
| Esc                                                   | Stops writing, and goes to **Send** if you wrote something. R writes on                                                                                            |
| A, D                                                  | **Allow**; **Deny** or **Dismiss**                                                                                                                                 |
| O                                                     | Opens the page the card asks about                                                                                                                                 |
| T                                                     | Opens the agent's terminal                                                                                                                                         |
| Space, Shift+Space                                    | A page down, or up                                                                                                                                                 |
| F6, Shift+F6                                          | Leaves the list: the next part of the page, or the one before. Esc outside a text box goes back to the terminal you had open last                                  |

In a text box Enter starts a new line. ⌘Enter and Ctrl+Enter send your answer beside a page too. They
never press **Allow**, **Dismiss** or a **Deny** without a reason.

For half a second after the cursor comes to another item, no key answers it, so a key pressed twice
answers one item, not two. The page then says "Too early, not taken". An item longer than the window
is read first: Enter, Space or ↓ reads on. A key only presses a button that is in sight. If it isn't, the first press
goes to it, and the next one answers.

## What went wrong

Failed turns, messages that couldn't be delivered, and what an agent raises offer **Reply**, which
sends the agent a message, **Send the message again**, or **Dismiss**. What you replied is listed under
Agent messages in the agent's Details.

To hear of all this on your phone, see [An alert on your phone](plugins.md#an-alert-on-your-phone).
