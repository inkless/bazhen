//! `bazhen <namespace> <verb>`: the daemon's command-line client. It holds no logic of the
//! daemon's: every verb is a call to the daemon's API over its Unix socket, except `start` and
//! `config check`, which run the daemon's own program, `service`, which has systemd start it,
//! `install`, which copies this build, `update`, which gets a newer one, `plugins example`, which writes files, `docs`, which prints
//! pages this program holds, and `terminals attach`, which holds a terminal's stream open over that
//! socket. Only the verbs whose object is Bazhen itself (`install`, `update`, `start`, `stop`, `restart`,
//! `status`, `doctor`) have no namespace.
//!
//! Its decoders are public so the fuzz targets in `fuzz/` can reach them.

mod absent;
mod answers;
mod app_env;
mod args;
pub mod attach;
mod call;
mod connect;
mod daemon_verbs;
mod docs;
mod doctor;
mod events;
mod fmt;
mod install;
mod lifecycle;
pub mod mcp;
mod opencode;
mod out;
mod paths;
mod plugins;
mod printers;
mod projects;
#[cfg(test)]
mod redaction;
mod remote;
pub mod reply;
mod restart;
mod screen;
mod service;
mod shells;
mod skills;
mod spending;
mod target;
mod tasks;
#[cfg(test)]
mod testing;
mod update;
mod waits;
mod worktrees;

/// The holder's frames, for the fuzz targets to name what a direct attachment sends.
pub use bazhen_holder_proto;
/// The protocol's messages, for the fuzz targets to name what they decode.
pub use bazhen_protocol;
/// How long the CLI waits on a call that starts a harness, for its tests to hold a run past.
pub use call::START;

use std::ffi::OsString;
use std::path::Path;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use call::{Daemon, Failed};
use out::Out;

/// How the CLI exits, each a contract a caller branches on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    Done,
    Failed,
    /// The command line doesn't say what to do.
    Usage,
    /// No daemon answers.
    NotRunning,
    /// `agents send --wait`: the message bounced.
    Bounced,
    /// `agents send --wait`: the message was still on its way when the wait ran out.
    Queued,
    /// `agents wait`, `shells wait`, `tasks wait` and `agents send --reply`: what was waited for
    /// hadn't happened when the wait ran out.
    TimedOut,
    /// `update --yes`: the new version can't go on with a terminal that is open.
    WouldLose,
    /// The status of the daemon's own program, as it exited.
    Code(u8),
}

impl Exit {
    pub fn code(self) -> u8 {
        match self {
            Self::Done => 0,
            Self::Failed => 1,
            Self::Usage => 2,
            Self::NotRunning => 3,
            Self::Bounced => 4,
            Self::Queued | Self::TimedOut => 5,
            Self::WouldLose => 6,
            Self::Code(code) => code,
        }
    }
}

pub(crate) const AGENTS_USAGE: &str = "usage:
  bazhen agents [list] [--on <computer>] [--json]
  bazhen agents whoami
  bazhen agents rename <agent> <name>
  bazhen agents notes <agent> [<project>/<folder> | --none]
  bazhen agents send <agent> [--on <computer>] (<text> | --file <path>) [--wait | --reply] [--timeout <seconds>] [--json]
  bazhen agents launch claude-code|codex|opencode|<launcher> [--dir <dir>] [--name <name>] [--project <project>] [--as <preset>] [--compact-window <tokens>] [--model <model>] [--effort <effort>] [--permission-mode <mode>] [--session <id>] [--json]
  bazhen agents sessions claude-code|codex [--dir <dir>] [--json]
  bazhen agents sessions <launcher> [--search <words>] [--json]
  bazhen agents connect <launcher> [--json]
  bazhen agents close <agent> [--confirm-busy] [--force] [--json]
  bazhen agents respawn <agent> [--json]
  bazhen agents restart <agent> [--confirm-busy] [--json]
  bazhen agents relaunch <agent> [--fresh] [--json]
  bazhen agents signal <agent> INT|TERM|HUP|KILL [--json]
  bazhen agents wait <agent> <state>|ended|ready|idle [--timeout <seconds>] [--json]
<agent> is an agent's name, as LK-201 or @LK-201, or its id, and <preset> one of the presets bazhen
presets lists. list --json is for a script: { agents: [{ id, name, project, state, activity, tasks:
[{ id }] }] }, and with --on { agents: [{ id, name }] }.
send --wait exits 0 once the agent has the message in a prompt (a turn cut short may
still get it again), 4 if it bounced, and 5 if it is still on its way when the timeout (60 s
unless given) runs out. send --reply, from inside an agent, waits instead for the agent's reply,
and prints who replied and the reply's id; the reply arrives as mail. An agent may send to itself,
as a note for later, but not with --wait or --reply. To be woken at a later time, it leaves
sleep 7200; bazhen agents send <its id> \"check the build\" running in the background and ends its turn.
Between two claude-code agents, their own SendMessage comes first, by name, and send is for when that
doesn't reach the agent or says the message is held, for --wait and --reply, and to answer what came by
send. No wait here sees a message sent with SendMessage, so wait idle may exit before the agent has
begun on it; SendMessage's own notify_when_idle tells when the agent is done with it.
notes shows the folder an agent keeps its own notes in, or sets it, as notes/printer-setup: a project,
then a folder in it, which need not be there yet. It takes the place of the one the agent's preset
names, and --none gives that one back. No file is moved, and the agent is told.
--on names another computer whose Bazhen is connected to this one: agents --on lists who is open
there, and send --on writes to one of them, waiting here while that computer can't be reached.
<launcher> is a name config.toml gives a command of yours that starts a harness; every start of
the agent goes through it.
launch starts in --dir, else where it runs, in the project --project names, else in the one whose
folder it starts in or under: one started in a git worktree outside that folder is in no project
unless --project says which. --compact-window sets the tokens of context the harness compacts at, on
every start of the agent. --model names the harness's model, --effort how hard it thinks, in one of
the harness's own words, as high: one the model doesn't take is refused with those it does, but goes
unchecked through a <launcher>, whose models aren't asked for. opencode takes an effort only with a
model. What config.toml names for a <launcher>, or under [harnesses] for a harness by itself, counts
where a new session's launch names no model, or that one, and is kept for every start of the agent.
--permission-mode says what the agent may do unasked: ask, acceptEdits, auto or plan for claude-code,
ask, auto or readOnly for codex, ask, acceptEdits or plan for opencode; each holds on every start of
the agent. A new agent started by an agent gets its starter's mode unless its start names one.
--session starts it on a copy of one of the folder's past sessions, which agents sessions
lists, newest first, with the agent that holds each; the original is left as it was.
A <launcher> config.toml calls remote has its sessions on another computer: agents sessions <launcher>
lists those there, newest first, with the agent on each, and launch <launcher> starts an agent on a new
one, in the folder there that --dir names, else in the one repository they are in. --session goes on
with one of them, itself and not a copy, on its own model. The settings there say what the agent may
do. It is in its starter's project, or for a person in none unless --project names one. It takes no
message, task or --as yet.
connect opens the way to that computer, with the command config.toml gives for it, and waits until it
is open or that failed. It may start the computer, which can take minutes, so only a person runs it,
and nothing else does: a list or a launch says that it isn't connected.
close --confirm-busy ends what runs in the agent's shells; --force records closed an agent whose
terminal's server can't be shown gone, though it may still run. It exits 5 if the agent stays
closing, which Bazhen then finishes by itself. An agent may close any agent, with neither option.
restart stops a running agent and starts it again on its conversation: text typed in its prompt and
not sent is lost, and one at work, or that may be, is refused without --confirm-busy. respawn has an agent that exited go on in its own
conversation, and relaunch one that is lost, with --fresh in a new one when the old one can't resume.
An agent that hangs, as bazhen terminals screen <agent> shows, is ended with signal TERM, then
respawned.
launch, respawn, restart and relaunch wait up to 60 s for the harness to start, and exit 5 if the agent is
starting still, or may yet start; --json then prints launch's answer so far, or the agent as the
daemon's state holds it.
wait exits 0 once the agent is in <state>, closed or failed for ended, running for ready (its
harness is up), or idle: its harness ended a turn after every message sent to it arrived. It
exits 1, saying why, if the agent ended otherwise, or can't get there by itself, as when its program
is gone, its turn failed or its limit is used up; 4 if a --reply message bounced; and 5 if the
timeout (60 s unless given, at least 1) runs out. --json prints the daemon's whole answer. An agent
runs a wait in the background and acts when it exits. Codex isn't woken by that: there, run it outside
the sandbox, with ; bazhen agents send <its id> \"<what it waited for>\" after it.";

pub(crate) const TASKS_USAGE: &str = "usage:
  bazhen tasks [list] [--all] [--json]
  bazhen tasks [list] --find <words>
  bazhen tasks show <task> [--json]
  bazhen tasks create --title <title> (--brief <text> | --brief-file <path>) [--project <project>] [--parent <task>] [--launch claude-code|codex|opencode|<launcher> [--model <model>] [--effort <effort>] [--dir <dir>] [--as <preset>] [--worktree | --no-worktree | --in <task> | --from <task>]]
  bazhen tasks start <task> --launch claude-code|codex|opencode|<launcher> [--model <model>] [--effort <effort>] [--dir <dir>] [--as <preset>] [--worktree | --no-worktree | --in <task> | --from <task>]
  bazhen tasks done [<task>] [--note <text>] [--cascade]
  bazhen tasks cancel <task> [--note <text>] [--cascade]
  bazhen tasks reopen <task> [--note <text>]
  bazhen tasks set <task> [--waits-on <task>,<task>|none] [--later|--now]
  bazhen tasks link <task> <address> [--name <name>] [--labels <label>[:<tone>],…|none]
  bazhen tasks link <task> <address> --remove
  bazhen tasks links check
  bazhen tasks note [<task>] <text>
  bazhen tasks wait <task> done [--timeout <seconds>] [--json]
You and any agent may do each of these to any task. <preset> is one of the presets bazhen presets lists.
show prints a task in full, with its folder and its parts. --json is for a script: list prints
{ tasks: [{ id, title, agents: [{ id, name }] }] }, and show { id, title, project, state, agents,
parts: [{ id, title, state }], links: [{ address }] }, where agents are those on the task now.
create makes the task in the project
--project names, else in its --parent's, else in the one whose folder it runs in or under, as agents
launch, or in none. An agent's is in the agent's own project, else in its --parent's, and --project
may name no other. create --parent makes the task a part of <task>. start launches a new agent for an
open task nobody is on, and create --launch does so for the task it makes. Bazhen names the agent by
the task's short id, as LK-214, and it works on that task alone.
In a git repository it gets a worktree of its own, ~/.bazhen/worktrees/LK-214/<repository>, on a new
branch LK-214, or as [worktrees] branch in config.toml names it, from the repository's main branch,
and what start prints says so. The task's next
agent goes on in it. bazhen projects worktrees turns that off for a project; --worktree and
--no-worktree say it for one start. --in starts the agent in the worktree of another task, as to
review it; --from starts a new worktree from what another task's has committed. --dir names the
directory. Without it that is where the command runs, or for an agent's start that agent's own, if
the task is in no project or that is in the project's folder or in a worktree of its repository; else
it is the project's folder, and what start prints says so. <launcher> is a name config.toml gives a
command of yours that starts a harness, and the agent starts through it; --launcher <launcher> says
the same, alone or with its harness after --launch. --model and --effort choose what the harness runs
on, as agents launch says, for every start of the agent. Both wait for the harness to start, as
agents launch, and exit 5 if the launch is under way still. done finishes the task, for every agent
on it, whoever gives it. The agent on the task it is part of is told, else the one that made it; the
human isn't. Its open parts stay open, and so do a cancelled task's, unless --cascade cancels them.
note says in a line how the task stands, which people see beside its agent.
reopen opens a done or cancelled task again, with the note as what to change, and gives it back to
its agent if that one is still there and on no other task, else leaves nobody on it. set says what
the task waits for, in place of what was said before, and with --later puts it off until --now or
until an agent is given it; it holds nothing back. link puts an address on the task, such as a pull
request's, with a name and labels people see beside it, all its labels in place of those before;
Bazhen tells no one of them. <tone> is neutral, accent, positive, caution, attention or danger.
links check is for whoever writes a plugin's script that keeps the labels up to date: it reads what the
script printed on stdin, says why each line that can't be used can't be, and exits 1 if there is one.
It looks at the number and length of labels, the name and the tone, but not at whether a link has
that id.
wait exits 0 once the task is done, 1 if it is cancelled, or open with the last agent on it closed
or failed to start, and 5 if the timeout runs out, as agents wait.";

pub(crate) const INBOX_USAGE: &str = "usage:
  bazhen inbox escalate <question> [--option <answer>]...
  bazhen inbox escalate <question> --page <file>
  bazhen inbox withdraw <question's id>
  bazhen inbox list --json
escalate asks the human one thing, with a card in Needs you; the answer reaches you as a message. If
you can't go on without it, end your turn: it wakes you. Never leave a question, or a request to
approve something, only in your text, even while the human is talking with you: they may not see it.
Only while they are may you use your own question tool instead: until they answer it you stand still,
and what Bazhen has for you waits. If they answer in the terminal first, take the card back with
withdraw. A refused call that you can't go on without needs a card too: say what was refused.
- The first line is the question alone, clear by itself, in at most 120 characters, an address in it
  counted.
- Below it, after a line break, only what they need to decide, in short lines or a list, and what you
  recommend. At most 500 characters in all. The rest goes in a file of your task's folder, or your
  project's: give its whole path or its address, which is a link there.
- --option, two to four times, is an answer they can pick, short, with what it means after a colon.
  End the one you recommend with (recommended). They can always answer in their own words.
- Two decisions are two questions, unless one hangs on the other. Several that belong together, as in
  a design, go on one page, as below.
For example, with real line breaks, not \\n:
  bazhen inbox escalate \"May I take the old search page away on Monday?

  Nobody opened it last month, and it is an hour's work to bring back.
  - What it could do, and where that is now: <the whole path of your file>
  - Until Monday I go on with the new page.\" \\
    --option \"Yes: I take it away on Monday (recommended)\" \\
    --option \"Not yet: I ask again in a month\" \\
    --option \"Keep it: I put a link to it on the new page\"
--page asks everything a page of yours asks, in one card: the human picks an answer to each on the page
and can add their own words. The page is an .html file in your task's folder, or your project's. Mark
the element that asks with data-decision and, after it, two to six that each show an answer with
data-option, written as for --option:
  <h2 data-decision=\"Where does the list stand?\">Where the list stands</h2>
  <section data-option=\"Left: as in Tasks (recommended)\">...</section>
  <section data-option=\"On top: it leaves the page its width\">...</section>
If the page has a mistake, nothing is asked and each is named. The answers reach you as messages, some
at a time or all at once, and the card closes by itself once every decision has one. If you take the
last one without an answer off the page, withdraw your question.
To ask another agent, send it a message, as bazhen agents send --help says. withdraw takes back a
question of yours that is still open, by the id escalate printed. list is for a script of the human's,
such as a plugin's: what is open in Needs you, as { needsYou, openCount, open: [{ agent: { id, name },
project, kind, question, since }] }. No agent can read it.";

pub(crate) const PRESETS_USAGE: &str = "usage:
  bazhen presets [list]
A preset is what an agent started with --as is told. A file of yours adds one, as
~/.config/bazhen/presets/tester.md, or takes the place of Bazhen's own, as worker.md there. What you
write in ~/.config/bazhen/AGENTS.md is told to agents after Bazhen's text and their preset; a file in
~/.config/bazhen/prompts/ takes the place of Bazhen's text. With BAZHEN_HOME set, all of these are in
$BAZHEN_HOME/config. bazhen docs presets says how to write them, and bazhen docs presets/worker.md
prints Bazhen's own, to begin from.";

pub(crate) const SHELLS_USAGE: &str = "usage:
  bazhen shells [list] [--all] [--json]
  bazhen shells open [<agent> | --dir <dir>] [--json]
  bazhen shells close <shell> [--confirm-busy] [--force] [--json]
  bazhen shells wait <shell> <state>|ended [--timeout <seconds>] [--json]
shells list shows the shells neither closed nor failed, --all every one. A shell opens beside
<agent>, in its directory, else in --dir, else where it runs. <shell> is a shell's id, or a name
one open shell has, in any case. close --confirm-busy ends what runs in it; --force records
closed a shell whose server can't be shown gone, and it exits 5 if the shell stays closing, which
Bazhen then finishes by itself. wait exits as agents wait does.";

pub(crate) const PROJECTS_USAGE: &str = "usage:
  bazhen projects [list] [--json]
  bazhen projects add <name> <folder> [--no-worktrees] [--json]
  bazhen projects folder <project> <folder> [--json]
  bazhen projects prefix <project> <letters> [--json]
  bazhen projects worktrees <project> on|off [--json]
  bazhen projects forget <project> [--json]
A project is a name to start agents under and the folder they start in. <project> is a project's
name, in any case, or its id. folder gives it another folder. prefix has the ids of its new tasks
start with the 2 to 4 letters given, as LK-214; the tasks there are keep theirs. worktrees says
whether each agent started on a task in it gets a git worktree of its own, as it does until you turn
that off; the worktrees there are stay. forget leaves its agents, its folder and what is in it as
they are. list --json is for a script: { projects: [{ name, folder, prefix }], projectCount }.";

pub(crate) const WORKTREES_USAGE: &str = "usage:
  bazhen worktrees [list] [--all] [--json]
  bazhen worktrees create <folder> [--task <task>] [--json]
  bazhen worktrees remove <task> [--force] [--json]
A worktree is the git worktree the agents of one task work in, on a branch of the same name, or one
named as [worktrees] branch in config.toml says.
create makes the task one more, of the repository <folder> is in, for a change there, and says where
it is; the one the task has of it, if it has. An agent's is of its own task unless --task names one.
list shows each and why it can't go yet, if it can't: in a repository, its folder or any worktree of
it, only that repository's, and how many others there are; --all, or anywhere else, every one. list
--json is for a script: { worktrees: [{ name, folder, repository, branch, keeps }], others }.
remove takes the task's away, and the branch with each, where nothing would be lost: no agent of the
task is open and no shell in any of them, no change in it isn't committed, and the repository's main
branch has every commit. Files git ignores go with it, and it doesn't say so, an .env an agent wrote
there too; only those .worktreeinclude names keep it, while they differ from the ones in the
repository's own folder. A done task's go by themselves in the same way as its last agent closes.
--force, for a person alone, takes away what is in it too, though not while such an agent or shell is
open; a branch with commits that main doesn't have still stays.";

pub(crate) const SPENDING_USAGE: &str = "usage:
  bazhen spending [--days 1|7|30] [--project <project>] [--json]
spending shows what agents spent today and on the days before it, 7 days in all unless --days says
otherwise: by day, by project, and by agent, the most first. Dollars are the harness's own estimate at
list price, even on a subscription, and not your bill; a harness that gives no price has its tokens
shown, never added to the dollars. An agent whose harness says neither is not known. Only a person can
run it, not an agent.";

pub(crate) const EVENTS_USAGE: &str = "usage:
  bazhen events follow [--after <event>] [--json]
events follow prints each event as it happens, after the event --after names if given, until
Ctrl-C, which may wait up to 5 s for a call to the daemon to end; when the daemon goes away it
tries again until it is back.";

const DAEMON_USAGE: &str =
    "usage: bazhen <start|stop|restart|status|doctor|env refresh> [--home <dir>] [--port <port>]
  bazhen start --login-env
restart stops the Bazhen that runs and starts it again with the home and the settings it had, so it takes
no --port. It first looks whether the installed one can start with them, and stops nothing if it can't.
start --login-env is what Bazhen's desktop app runs. It finds Bazhen's home by the environment your login
shell has, never by the app's own, and prints where Bazhen answers as one line of JSON.";

/// Said to whoever asks for it by name alone: only the desktop app runs it.
const FIND_USAGE: &str = "usage: bazhen find --login-env
It is what Bazhen's desktop app runs: it prints which bazhen your login shell would run, as one line of
JSON, and runs none.";

const HELP_USAGE: &str = "usage: bazhen [<command>] --help
  bazhen --version
--help runs nothing: it prints all of this, or with a command only the part that command is in, as
bazhen agents send --help prints that of bazhen agents.";

const APPROVER_USAGE: &str = "usage: bazhen approver off";

const CONFIG_USAGE: &str = "usage: bazhen config <check | apply> [--home <dir>]
config.toml is yours to write, with only the settings you change: ~/.config/bazhen/config.toml, or
$BAZHEN_HOME/config/config.toml with BAZHEN_HOME set. bazhen docs configuration has every setting.
config check names the mistakes in config.toml, each with its line or its setting, and exits 1 if
there is one. Run it again once they are put right: settings that clash are named one at a time. It
only reads, so it needs no running daemon and changes nothing.
config apply has the running daemon take config.toml as it is now, and says which settings count now
and which after a restart. With a mistake in the file it names them and changes nothing.";

const DEVICES_USAGE: &str = "usage: bazhen devices [list | pair | revoke <id>]";

const REMOTE_USAGE: &str = "usage:
  bazhen remote app
  bazhen remote mail
remote app is what Bazhen's desktop app on another computer runs here, over your own ssh: it prints
which Bazhen this is and the port it listens on, then the short passes that let the app in, until its
input ends. bazhen devices lists that computer, and revoke keeps it out from then on. It gives
nothing in a terminal, or to an ssh key held to one command.
remote mail is what Bazhen on another computer runs here, over your own ssh, so that the agents of
both can write to each other: it carries their messages and the names of those that are open, until
its input ends. An ssh key held to this one command may run it. It runs in no terminal.";

pub(crate) const TERMINALS_USAGE: &str = r"usage:
  bazhen terminals attach <agent|shell|terminal> [--direct] [--detach-keys <keys>] [--home <dir>]
  bazhen terminals screen <agent|shell|terminal> [--history <n>] [--json] [--home <dir>]
attach: Ctrl-] Ctrl-] detaches, or the keys --detach-keys or attach.detach_keys in config.toml
name, such as ctrl-p,ctrl-q; a second kill ends it at once, after which `reset` repairs the
terminal. --direct types only while no daemon is there, and lets go of the input once one is
back. A passive CLI view with a different grid size can wrap and scroll differently from the holder.
screen prints the screen shown as text, after the newest <n> rows of its history (0 unless
given, at most 10000), and reads a terminal whose program has exited too. An agent may read any
agent's screen, never a shell's.";

/// The usage of every verb.
pub(crate) fn usage() -> String {
    [
        HELP_USAGE,
        DAEMON_USAGE,
        install::INSTALL_USAGE,
        update::UPDATE_USAGE,
        update::rollback::ROLLBACK_USAGE,
        service::SERVICE_USAGE,
        CONFIG_USAGE,
        DEVICES_USAGE,
        REMOTE_USAGE,
        APPROVER_USAGE,
        TERMINALS_USAGE,
        AGENTS_USAGE,
        TASKS_USAGE,
        INBOX_USAGE,
        PRESETS_USAGE,
        skills::SKILLS_USAGE,
        plugins::PLUGINS_USAGE,
        docs::DOCS_USAGE,
        SHELLS_USAGE,
        PROJECTS_USAGE,
        WORKTREES_USAGE,
        SPENDING_USAGE,
        EVENTS_USAGE,
        mcp::MCP_USAGE,
        opencode::OPENCODE_USAGE,
    ]
    .join("\n")
}

/// Each namespace, with the usage a verb it doesn't have is answered with.
const NAMESPACES: [(&str, &str); 19] = [
    ("agents", AGENTS_USAGE),
    ("tasks", TASKS_USAGE),
    ("inbox", INBOX_USAGE),
    ("presets", PRESETS_USAGE),
    ("skills", skills::SKILLS_USAGE),
    ("plugins", plugins::PLUGINS_USAGE),
    ("shells", SHELLS_USAGE),
    ("projects", PROJECTS_USAGE),
    ("worktrees", WORKTREES_USAGE),
    ("spending", SPENDING_USAGE),
    ("events", EVENTS_USAGE),
    ("devices", DEVICES_USAGE),
    ("remote", REMOTE_USAGE),
    ("approver", APPROVER_USAGE),
    ("terminals", TERMINALS_USAGE),
    ("env", DAEMON_USAGE),
    ("service", service::SERVICE_USAGE),
    ("config", CONFIG_USAGE),
    ("docs", docs::DOCS_USAGE),
];

/// What `--help` prints for the command `p` names: the part of the usage that command is in, all of
/// it for none, and nothing for a word that starts no command.
fn help(p: &args::Parsed) -> Option<String> {
    let text = match p.word(0) {
        None => return Some(usage()),
        Some("start" | "stop" | "restart" | "status" | "doctor") => DAEMON_USAGE,
        Some("install") => install::INSTALL_USAGE,
        Some("update") => update::UPDATE_USAGE,
        Some("rollback") => update::rollback::ROLLBACK_USAGE,
        Some("find") => FIND_USAGE,
        Some("mcp") => mcp::MCP_USAGE,
        Some("opencode") => opencode::OPENCODE_USAGE,
        Some(namespace) => NAMESPACES.iter().find(|(name, _)| *name == namespace)?.1,
    };
    Some(text.to_owned())
}

/// The code a command runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Handler {
    /// The verbs an agent runs on tasks and on other agents, on its own socket when it has one.
    Fleet(&'static str),
    Lifecycle,
    Shells,
    Projects,
    Worktrees,
    Spending,
    Wait(waits::Noun),
    Follow,
    Attach,
    Screen,
    Start,
    Find,
    Stop,
    Restart,
    Update,
    Rollback,
    Status,
    Doctor,
    Install,
    Service,
    /// What the service's unit runs.
    ServiceRun,
    Pair,
    Devices,
    Remote,
    RemoteMail,
    EnvRefresh,
    ApproverOff,
    ConfigCheck,
    Links,
    ConfigApply,
    PluginExample,
    SkillExample,
    Docs,
    /// The agent verbs as MCP tools, for a Codex thread.
    Mcp,
    /// opencode for one agent, in its terminal.
    Opencode,
}

/// The code the command `p` names runs on, and how many of its first words name the namespace
/// that code doesn't read: `agents send` reaches `send` as its first word.
fn route(p: &args::Parsed) -> Option<(Handler, usize)> {
    use Handler::{
        ApproverOff, Attach, ConfigApply, ConfigCheck, Devices, Docs, Doctor, EnvRefresh, Find,
        Fleet, Follow, Install, Lifecycle, Links, Mcp, Opencode, Pair, PluginExample, Projects,
        Remote, RemoteMail, Restart, Rollback, Screen, Service, ServiceRun, Shells, SkillExample,
        Spending, Start, Status, Stop, Update, Wait, Worktrees,
    };
    Some(match (p.word(0)?, p.word(1)) {
        ("mcp", _) => (Mcp, 0),
        ("opencode", _) => (Opencode, 0),
        ("start", _) => (Start, 0),
        ("find", _) => (Find, 0),
        ("stop", _) => (Stop, 0),
        ("restart", _) => (Restart, 0),
        ("status", _) => (Status, 0),
        ("doctor", _) => (Doctor, 0),
        ("install", _) => (Install, 0),
        ("update", _) => (Update, 0),
        ("rollback", _) => (Rollback, 0),
        ("service", Some("install" | "remove" | "status")) => (Service, 0),
        ("service", Some("run")) => (ServiceRun, 0),
        ("agents", None | Some("list")) => (Fleet(AGENTS_USAGE), 0),
        ("agents", Some("whoami" | "rename" | "notes" | "send")) => (Fleet(AGENTS_USAGE), 1),
        (
            "agents",
            Some(
                "launch" | "sessions" | "connect" | "close" | "respawn" | "restart" | "relaunch"
                | "signal",
            ),
        ) => (Lifecycle, 1),
        ("agents", Some("wait")) => (Wait(waits::Noun::Agent), 1),
        (
            "tasks",
            None
            | Some(
                "list" | "show" | "create" | "start" | "done" | "cancel" | "reopen" | "set"
                | "link" | "note",
            ),
        ) => (Fleet(TASKS_USAGE), 0),
        ("tasks", Some("links")) => (Links, 0),
        ("tasks", Some("wait")) => (Wait(waits::Noun::Task), 1),
        ("inbox", Some("escalate" | "withdraw" | "list")) => (Fleet(INBOX_USAGE), 1),
        ("presets", None | Some("list")) => (Fleet(PRESETS_USAGE), 0),
        ("skills", Some("example")) => (SkillExample, 0),
        ("skills", _) => (Fleet(skills::SKILLS_USAGE), 0),
        ("plugins", Some("example")) => (PluginExample, 0),
        ("docs", _) => (Docs, 0),
        ("shells", None | Some("list" | "open" | "close")) => (Shells, 0),
        (
            "projects",
            None | Some("list" | "add" | "folder" | "prefix" | "worktrees" | "forget"),
        ) => (Projects, 0),
        ("worktrees", None | Some("list" | "create" | "remove")) => (Worktrees, 0),
        ("spending", _) => (Spending, 0),
        ("shells", Some("wait")) => (Wait(waits::Noun::Shell), 1),
        ("events", Some("follow")) => (Follow, 0),
        ("terminals", Some("attach")) => (Attach, 1),
        ("terminals", Some("screen")) => (Screen, 1),
        ("devices", Some("pair")) => (Pair, 0),
        ("devices", None | Some("list" | "revoke")) => (Devices, 0),
        ("remote", Some("app")) => (Remote, 0),
        ("remote", Some("mail")) => (RemoteMail, 0),
        ("env", Some("refresh")) => (EnvRefresh, 0),
        ("approver", Some("off")) => (ApproverOff, 0),
        ("config", Some("check")) => (ConfigCheck, 0),
        ("config", Some("apply")) => (ConfigApply, 0),
        _ => return None,
    })
}

/// The most words `handler` takes, with what it is called and the usage a word past them gets,
/// for the handlers that don't count their own.
fn most_words(handler: Handler, p: &args::Parsed) -> Option<(usize, &'static str)> {
    use Handler::{
        ApproverOff, ConfigApply, ConfigCheck, Devices, Docs, Doctor, EnvRefresh, Find, Install,
        Links, Mcp, Opencode, Pair, PluginExample, Remote, RemoteMail, Restart, Rollback, Service,
        ServiceRun, SkillExample, Start, Status, Stop, Update,
    };
    match handler {
        Mcp => Some((1, mcp::MCP_USAGE)),
        Opencode => Some((opencode::most_words(p), opencode::OPENCODE_USAGE)),
        Start | Stop | Status | Doctor => Some((1, DAEMON_USAGE)),
        Restart => Some((
            1 + usize::from(p.word(1).is_some_and(restart::is_second)),
            DAEMON_USAGE,
        )),
        Find => Some((1, FIND_USAGE)),
        Install => Some((1, install::INSTALL_USAGE)),
        Update => Some((
            1 + 2 * usize::from(p.word(1).is_some_and(update::is_second)),
            update::UPDATE_USAGE,
        )),
        Rollback => Some((
            update::rollback::most_words(p.word(1)),
            update::rollback::ROLLBACK_USAGE,
        )),
        Service | ServiceRun => Some((2, service::SERVICE_USAGE)),
        EnvRefresh => Some((2, DAEMON_USAGE)),
        ApproverOff => Some((2, APPROVER_USAGE)),
        ConfigCheck | ConfigApply => Some((2, CONFIG_USAGE)),
        Links => Some((3, TASKS_USAGE)),
        PluginExample => Some((3, plugins::PLUGINS_USAGE)),
        SkillExample => Some((3, skills::SKILLS_USAGE)),
        Docs => Some((2, docs::DOCS_USAGE)),
        Pair => Some((2, DEVICES_USAGE)),
        Remote | RemoteMail => Some((2, REMOTE_USAGE)),
        Devices => match p.word(1) {
            None => None,
            Some("revoke") => Some((3, DEVICES_USAGE)),
            Some(_) => Some((2, DEVICES_USAGE)),
        },
        _ => None,
    }
}

/// Whether the command `p` names may be given `--on`.
fn takes_on(p: &args::Parsed) -> bool {
    p.word(0) == Some("agents") && matches!(p.word(1), None | Some("list" | "send"))
}

const ON_ELSEWHERE: &str = "--on is for agents send and agents list: only messages go to another \
     computer. Ask an agent there to do the rest, or open that computer in Bazhen's desktop app";

/// What a command line that names no command is told: its namespace's usage when it names one.
fn unknown(p: &args::Parsed) -> String {
    let namespace = p.word(0).unwrap_or_default();
    if namespace == "roles" {
        return format!("roles are presets now: run bazhen presets\n{PRESETS_USAGE}");
    }
    match NAMESPACES.iter().find(|(name, _)| *name == namespace) {
        Some((name, text)) => match p.word(1) {
            Some(verb) => format!("{name} has no verb {verb}\n{text}"),
            None => format!("{name} needs a verb\n{text}"),
        },
        None => usage(),
    }
}

const NOT_RUNNING: &str = "bazhen is not running; start it with `bazhen start`";

/// Why a Codex agent's command may reach no daemon though the one that launched it runs: Codex's
/// `include_only` drops the `BAZHEN_SOCKET` its thread sets, where Bazhen can't widen it.
const THREAD_WITHOUT_SOCKET: &str = "this command runs in a Codex thread with no BAZHEN_SOCKET: if \
     Bazhen launched this agent, Codex's shell_environment_policy may leave the variable out, and \
     `bazhen doctor` on that daemon says whether it does";

/// What a call that no daemon answered says: that none is running, only where none is, else what
/// was seen of the one that may be. `in_thread` is whether the caller is a Codex thread's command.
fn not_running(socket: &paths::Socket, in_thread: bool) -> String {
    let path = Path::new(&socket.path);
    match absent::presence(path) {
        absent::Presence::Absent if socket.from_env => format!(
            "bazhen is not running on BAZHEN_SOCKET {}; run with BAZHEN_SOCKET= to reach the \
             daemon your home names",
            socket.path
        ),
        absent::Presence::Absent if in_thread => format!("{NOT_RUNNING}\n{THREAD_WITHOUT_SOCKET}"),
        absent::Presence::Absent => NOT_RUNNING.to_owned(),
        absent::Presence::Unbound { lock } => absent::unbound_text(&lock),
        absent::Presence::Unanswering(why) => absent::unanswering_text(path, &why),
    }
}

/// Runs the command line this process was given.
pub fn main(version: &str) -> ExitCode {
    let mut out = Out::default();
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    // It asks no daemon, whose version `bazhen status` says.
    if args == ["--version"] {
        out.line(&format!("bazhen {version}"));
        return ExitCode::SUCCESS;
    }
    ExitCode::from(run(version, args, &mut out).code())
}

fn run(version: &str, args: Vec<OsString>, out: &mut Out) -> Exit {
    let p = match args::parse(args) {
        Ok(p) => p,
        Err(args::BadLine(message)) => {
            out.err(&format!("{message}\n{}", usage()));
            return Exit::Usage;
        }
    };
    if p.has("help")
        && let Some(text) = help(&p)
    {
        out.line(&text);
        return Exit::Done;
    }
    let Some((handler, namespace)) = route(&p) else {
        out.err(&unknown(&p));
        return Exit::Usage;
    };
    if let Some((most, text)) = most_words(handler, &p)
        && let Some(extra) = p.word(most)
    {
        let verb = (0..most)
            .filter_map(|n| p.word(n))
            .collect::<Vec<_>>()
            .join(" ");
        out.err(&format!("{verb} takes no {extra}\n{text}"));
        return Exit::Usage;
    }
    if p.has("on") && !takes_on(&p) {
        out.err(ON_ELSEWHERE);
        return Exit::Usage;
    }
    // These reach no socket: they hand `--home` to the daemon's program, or need no daemon.
    let own_program = matches!(
        handler,
        Handler::Start
            | Handler::Find
            | Handler::ServiceRun
            | Handler::ConfigCheck
            | Handler::Links
            | Handler::PluginExample
            | Handler::SkillExample
            | Handler::Docs
            | Handler::Opencode
    );
    let inputs = inputs(p.value("home"), !own_program);
    let socket = match paths::socket(&inputs, paths::same_socket) {
        Ok(socket) => socket,
        Err(refused) => {
            out.err(&refused.to_string());
            return Exit::Failed;
        }
    };
    let daemon = Daemon::at(&socket.path);
    let in_thread = std::env::var_os("CODEX_THREAD_ID").is_some_and(|t| !t.is_empty());
    dispatch(
        version,
        handler,
        &p.skip(namespace),
        &socket,
        &daemon,
        in_thread,
        out,
    )
}

/// Runs the verb `handler` names on the command line `v`, its namespace's words gone, against
/// `daemon` on `socket`, and says how it went. `in_thread` is whether the caller is a Codex
/// thread's command, and `version` this build's.
fn dispatch(
    version: &str,
    handler: Handler,
    v: &args::Parsed,
    socket: &paths::Socket,
    daemon: &Daemon,
    in_thread: bool,
    out: &mut Out,
) -> Exit {
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0);
    // Where the home is, for what goes by the service.
    let home = || inputs(v.value("home"), true);
    let result = match handler {
        Handler::Fleet(usage_text) => tasks::run(v, daemon, now_ms, usage_text, out),
        Handler::Lifecycle => lifecycle::run(v, daemon, out),
        Handler::Shells => shells::run(v, daemon, out),
        Handler::Projects => projects::run(v, daemon, out),
        Handler::Worktrees => worktrees::run(v, daemon, out),
        Handler::Spending => spending::run(v, daemon, out),
        Handler::Wait(noun) => waits::run(v, noun, daemon, out),
        Handler::Follow => events::run_follow(v, daemon, out),
        Handler::Attach => attach::run(v, Path::new(&daemon.socket()), daemon, out),
        Handler::Screen => screen::run(v, daemon, out),
        Handler::Start => Ok(daemon_verbs::start(
            v,
            DAEMON_USAGE,
            daemon,
            &home().paths,
            out,
        )),
        Handler::Find => Ok(daemon_verbs::find(v, FIND_USAGE, out)),
        Handler::ConfigCheck => Ok(daemon_verbs::config_check(v, out)),
        Handler::Links => Ok(daemon_verbs::links(v, TASKS_USAGE, out)),
        Handler::PluginExample => Ok(plugins::example(v, out)),
        Handler::SkillExample => Ok(skills::example(v, out)),
        Handler::Docs => Ok(docs::run(v, out)),
        Handler::Stop => {
            let env = std::env::vars_os().collect();
            let inputs = home().paths;
            let service = service::Service::of(&socket.path, &inputs, env);
            daemon_verbs::stop(daemon, service.as_ref(), &inputs, out)
        }
        Handler::Restart => restart::run(v, socket, daemon, &home().paths, out),
        Handler::Install => install::run(v, version, Path::new(&home().paths.home), daemon, out),
        Handler::Update => update::run(v, version, socket, daemon, &home().paths, out),
        Handler::Rollback => update::rollback::run(v, version, socket, daemon, &home().paths, out),
        Handler::Service => service::run(v, socket, daemon, &home(), out),
        Handler::ServiceRun => Ok(service::hand_over(&home(), out)),
        Handler::Status => daemon_verbs::status(daemon, version, &home().paths, out),
        Handler::Doctor => daemon_verbs::doctor(daemon, version, socket, &home().paths, out),
        Handler::Pair => daemon_verbs::pair(daemon, out),
        Handler::Devices => daemon_verbs::devices(v, daemon, now_ms, out),
        Handler::Remote => Ok(remote::run(daemon, out)),
        Handler::RemoteMail => Ok(remote::mail::run(daemon, out)),
        Handler::EnvRefresh => daemon_verbs::env_refresh(daemon, out),
        Handler::ApproverOff => daemon_verbs::approver_off(daemon, out),
        Handler::ConfigApply => daemon_verbs::config_apply(daemon, out),
        Handler::Mcp => Ok(mcp::serve(v, socket, out)),
        Handler::Opencode => Ok(opencode::start(v, out)),
    };
    match result {
        Ok(exit) => exit,
        Err(Failed::NotRunning) => {
            out.err(&not_running(socket, in_thread));
            Exit::NotRunning
        }
        Err(Failed::Refused(message) | Failed::NoRoute(message) | Failed::Unsendable(message)) => {
            out.err(&message);
            Exit::Failed
        }
        Err(Failed::Rejected(rejection)) => {
            out.err(&rejection.to_string());
            Exit::Failed
        }
    }
}

/// This process's inputs to the socket's place: `BAZHEN_SOCKET` if `with_socket`, then `--home`,
/// then `BAZHEN_HOME`.
fn inputs(home_flag: Option<&str>, with_socket: bool) -> paths::Inputs {
    paths::Inputs {
        bazhen_socket: std::env::var_os("BAZHEN_SOCKET")
            .filter(|_| with_socket)
            .map(|v| v.to_string_lossy().into_owned()),
        paths: bazhen_client::paths::Inputs::current(home_flag, rustix::process::getuid().as_raw()),
    }
}
