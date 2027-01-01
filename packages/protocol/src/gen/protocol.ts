// Written by `cargo xtask schema` from the Rust protocol crates. Don't edit it: change the Rust types.

import { z } from "zod";
import * as checks from "../checks.ts";

export const ActivitySource = z.enum(["native", "heuristic"]);
export type ActivitySource = z.infer<typeof ActivitySource>;

export const ActivityValue = z.enum(["working", "waiting_input", "needs_approval", "idle", "done", "failed", "limited", "unknown"]);
export type ActivityValue = z.infer<typeof ActivityValue>;

export const AgentArgs = z.object({ id: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), observed: z.number().int().min(0).max(100).refine(checks.listStep, checks.listStep.message).default(40) });
export type AgentArgs = z.infer<typeof AgentArgs>;

export const AgentCli = z.object({ expected: z.string().nullable(), onPath: z.string().nullable(), restart: z.boolean().optional() });
export type AgentCli = z.infer<typeof AgentCli>;

export const AgentColor = z.enum(["purple", "pink", "cyan"]);
export type AgentColor = z.infer<typeof AgentColor>;

export const AgentCommand = z.enum(["close", "respawn", "restart", "signal", "relaunch"]);
export type AgentCommand = z.infer<typeof AgentCommand>;

export const AgentCondition = z.enum(["starting", "running", "exited", "unknown", "lost", "closing", "closed", "failed", "ended", "ready", "idle"]);
export type AgentCondition = z.infer<typeof AgentCondition>;

export const AgentFailedReason = z.enum(["launch_rejected", "daemon_restart"]);
export type AgentFailedReason = z.infer<typeof AgentFailedReason>;

export const AgentIcon = z.enum(["flag", "hammer", "eye", "compass", "flask", "bug", "book", "pen", "shield", "star"]);
export type AgentIcon = z.infer<typeof AgentIcon>;

export const AgentListArgs = z.object({ live: z.number().int().min(0).max(200).refine(checks.listStep, checks.listStep.message).default(100) });
export type AgentListArgs = z.infer<typeof AgentListArgs>;

export const AgentListFields = z.object({ liveCount: z.number().int().min(0).max(9007199254740991) });
export type AgentListFields = z.infer<typeof AgentListFields>;

export const AgentListGroup = z.object({ agentIds: z.array(z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$"))), environmentId: z.string().regex(new RegExp("^env_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), id: z.string(), project: z.string() });
export type AgentListGroup = z.infer<typeof AgentListGroup>;

export const AgentName = z.string().regex(new RegExp("^(?!(?:host|env|agent|task|asgn|attn|ntc|msg|term|dev|att|lease|obs)_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$)[A-Za-z0-9][A-Za-z0-9_-]{0,39}$"), { message: "a name is 1 to 40 letters, digits, - or _, starts with a letter or digit, and isn't an id" });
export type AgentName = z.infer<typeof AgentName>;

export const AgentNamesArgs = z.object({ ids: z.array(z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$"))).max(64) });
export type AgentNamesArgs = z.infer<typeof AgentNamesArgs>;

export const AgentNamesFields = z.object({});
export type AgentNamesFields = z.infer<typeof AgentNamesFields>;

export const AgentNotesFolder = z.object({ folder: z.string().nullable(), path: z.string().nullable(), presetFolder: z.string().nullable(), set: z.boolean() });
export type AgentNotesFolder = z.infer<typeof AgentNotesFolder>;

export const AgentPageFields = z.object({ attentionCount: z.number().int().min(0).max(9007199254740991), observedCount: z.number().int().min(0).max(9007199254740991), shellCount: z.number().int().min(0).max(9007199254740991) });
export type AgentPageFields = z.infer<typeof AgentPageFields>;

export const AgentPlace = z.enum(["here", "elsewhere"]);
export type AgentPlace = z.infer<typeof AgentPlace>;

export const AgentShell = z.enum(["direct", "login"]);
export type AgentShell = z.infer<typeof AgentShell>;

export const AgentState = z.enum(["starting", "running", "exited", "unknown", "lost", "closing", "closed", "failed"]);
export type AgentState = z.infer<typeof AgentState>;

export const AnswerOption = z.object({ label: z.string(), recommended: z.boolean(), why: z.string().nullable() });
export type AnswerOption = z.infer<typeof AnswerOption>;

export const AnswerPageResponse = z.object({ messageId: z.string().regex(new RegExp("^msg_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")) });
export type AnswerPageResponse = z.infer<typeof AnswerPageResponse>;

export const AppFind = z.object({ bazhen: z.string().optional(), failed: z.string().optional(), path: z.string().optional(), shell: z.string() });
export type AppFind = z.infer<typeof AppFind>;

export const AppInstall = z.object({ folder: z.string(), version: z.string() });
export type AppInstall = z.infer<typeof AppInstall>;

export const AppKey = z.object({ action: z.string().max(64), chords: z.array(z.string().max(64)).max(4) });
export type AppKey = z.infer<typeof AppKey>;

export const AppStart = z.object({ already: z.boolean(), dataFolder: z.string().optional(), failed: z.string().optional(), page: z.string(), shell: z.string(), socket: z.string() });
export type AppStart = z.infer<typeof AppStart>;

export const ApplyConfigResponse = z.object({ afterRestart: z.array(z.string()), applied: z.array(z.string()), mistakes: z.array(z.string()) });
export type ApplyConfigResponse = z.infer<typeof ApplyConfigResponse>;

export const ApprovalDecision = z.enum(["allow", "deny"]);
export type ApprovalDecision = z.infer<typeof ApprovalDecision>;

export const ApprovalDetailField = z.enum(["tool", "command", "path", "cwd", "files", "input"]);
export type ApprovalDetailField = z.infer<typeof ApprovalDetailField>;

export const ApprovalFiles = z.object({ names: z.array(z.string()), total: z.number().int().min(0).max(9007199254740991).nullable() });
export type ApprovalFiles = z.infer<typeof ApprovalFiles>;

export const ApprovalInput = z.object({ cut: z.boolean(), loosens: z.boolean(), name: z.string(), text: z.string() });
export type ApprovalInput = z.infer<typeof ApprovalInput>;

export const ApproverBy = z.enum(["bazhen_rules", "user_rules"]);
export type ApproverBy = z.infer<typeof ApproverBy>;

export const AskMadePageRequest = z.object({ pressed: z.boolean() });
export type AskMadePageRequest = z.infer<typeof AskMadePageRequest>;

export const AskedDecisionRow = z.object({ isAnswered: z.boolean(), number: z.number().int().min(1).max(4294967295), question: z.string() });
export type AskedDecisionRow = z.infer<typeof AskedDecisionRow>;

export const AskedPagesArgs = z.object({});
export type AskedPagesArgs = z.infer<typeof AskedPagesArgs>;

export const AskedPagesFields = z.object({});
export type AskedPagesFields = z.infer<typeof AskedPagesFields>;

export const AssignmentEndReason = z.enum(["unassigned", "completed", "task_finished", "agent_closed", "parent_ended"]);
export type AssignmentEndReason = z.infer<typeof AssignmentEndReason>;

export const AssignmentEndedReason = z.enum(["unassigned", "completed"]);
export type AssignmentEndedReason = z.infer<typeof AssignmentEndedReason>;

export const AssignmentState = z.enum(["active", "ended"]);
export type AssignmentState = z.infer<typeof AssignmentState>;

export const AssignmentsArgs = z.object({ agent: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).optional() });
export type AssignmentsArgs = z.infer<typeof AssignmentsArgs>;

export const AttachmentEndReason = z.enum(["client_closed", "terminal_closed", "attach_failed", "daemon_restart", "disconnected", "evicted_slow", "timed_out", "replaced"]);
export type AttachmentEndReason = z.infer<typeof AttachmentEndReason>;

export const AttachmentMode = z.enum(["observe", "interactive"]);
export type AttachmentMode = z.infer<typeof AttachmentMode>;

export const AttentionAction = z.enum(["allow", "deny", "reply", "resend", "dismiss"]);
export type AttentionAction = z.infer<typeof AttentionAction>;

export const AttentionCloseReason = z.enum(["answered", "answered_in_tui", "timed_out", "superseded", "agent_closed", "stale", "replied", "dismissed", "resent"]);
export type AttentionCloseReason = z.infer<typeof AttentionCloseReason>;

export const AttentionClosedReason = z.enum(["answered_in_tui", "timed_out", "superseded", "agent_closed", "stale", "replied", "dismissed", "resent"]);
export type AttentionClosedReason = z.infer<typeof AttentionClosedReason>;

export const AttentionKind = z.enum(["approval", "question", "failed", "undeliverable", "escalation", "task_done", "stuck_starting"]);
export type AttentionKind = z.infer<typeof AttentionKind>;

export const AttentionState = z.enum(["open", "closed"]);
export type AttentionState = z.infer<typeof AttentionState>;

export const AwayHeld = z.enum(["connecting", "unreachable", "not_running", "no_bazhen", "no_ssh", "not_let_in", "host_unknown", "older_here", "older_there", "another_computer", "name_taken", "refused"]);
export type AwayHeld = z.infer<typeof AwayHeld>;

export const AwayRefused = z.enum(["agent_gone", "other", "bad_message", "no_agent", "no_mail", "disconnected"]);
export type AwayRefused = z.infer<typeof AwayRefused>;

export const AwayState = z.enum(["delivered", "waiting", "arrived", "read", "gone", "refused"]);
export type AwayState = z.infer<typeof AwayState>;

export const BackgroundKind = z.enum(["shell", "monitor", "subagent", "workflow", "job", "other"]);
export type BackgroundKind = z.infer<typeof BackgroundKind>;

export const BusyShell = z.object({ program: z.string().max(200), terminalId: z.string().regex(new RegExp("^term_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")) });
export type BusyShell = z.infer<typeof BusyShell>;

export const CallerResponse = z.object({ agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable() });
export type CallerResponse = z.infer<typeof CallerResponse>;

export const ChallengeResponse = z.object({ daemonId: z.string().regex(new RegExp("^host_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")) });
export type ChallengeResponse = z.infer<typeof ChallengeResponse>;

export const ChangeComputerRequest = z.object({ name: z.string().min(1).max(64).refine(checks.nameInACommand, checks.nameInACommand.message).optional(), ssh: z.string().regex(new RegExp("^(?:ssh:\\/\\/(?:[A-Za-z0-9_\\.][A-Za-z0-9_\\.-]*@)?[A-Za-z0-9_\\.:\\[][A-Za-z0-9_\\.:\\[\\]-]*|(?:[A-Za-z0-9_\\.][A-Za-z0-9_\\.-]*@)?[A-Za-z0-9_\\.:\\[][A-Za-z0-9_\\.:\\[\\]%-]*)$")).optional() });
export type ChangeComputerRequest = z.infer<typeof ChangeComputerRequest>;

export const ChangeProjectFolderRequest = z.object({ folder: z.string(), idempotencyKey: z.string().min(1).max(200) });
export type ChangeProjectFolderRequest = z.infer<typeof ChangeProjectFolderRequest>;

export const ChooseProjectPrefixRequest = z.object({ idempotencyKey: z.string().min(1).max(200), prefix: z.string().regex(new RegExp("^[A-Za-z]{2,4}$")) });
export type ChooseProjectPrefixRequest = z.infer<typeof ChooseProjectPrefixRequest>;

export const ClientEventFrame = z.object({ type: z.literal("visibility"), visible: z.boolean() });
export type ClientEventFrame = z.infer<typeof ClientEventFrame>;

export const CloseUpdateRequest = z.object({ version: z.string().regex(new RegExp("^(?:0|[1-9][0-9]{0,4})(?:\\.(?:0|[1-9][0-9]{0,4})){2}(?:-beta\\.[1-9][0-9]{0,4})?$")) });
export type CloseUpdateRequest = z.infer<typeof CloseUpdateRequest>;

export const CloseUpdateResponse = z.object({});
export type CloseUpdateResponse = z.infer<typeof CloseUpdateResponse>;

export const ClosedFrom = z.object({ id: z.string().regex(new RegExp("^dev_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), name: z.string() });
export type ClosedFrom = z.infer<typeof ClosedFrom>;

export const Colours = z.enum(["bazhen", "gruvbox", "everforest", "solarized", "catppuccin", "rose-pine", "tokyo-night"]);
export type Colours = z.infer<typeof Colours>;

export const CommandSocket = z.enum(["passes", "enterprise", "mdm", "system", "managedConfig", "unknown", "unread"]);
export type CommandSocket = z.infer<typeof CommandSocket>;

export const CompactWindowTokens = z.number().int().min(100000).max(10000000);
export type CompactWindowTokens = z.infer<typeof CompactWindowTokens>;

export const CompactedHook = z.object({ pid: z.number().int().min(-9007199254740991).max(9007199254740991), sessionId: z.string().nullable() });
export type CompactedHook = z.infer<typeof CompactedHook>;

export const CompactedSign = z.enum(["claude_hook", "codex_item", "opencode_message"]);
export type CompactedSign = z.infer<typeof CompactedSign>;

export const ComputerName = z.string().regex(new RegExp("^[A-Za-z0-9][A-Za-z0-9_-]{0,39}$"), { message: "a computer's name is 1 to 40 letters, digits, - or _, and starts with a letter or digit" });
export type ComputerName = z.infer<typeof ComputerName>;

export const ComputerPassRequest = z.object({ id: z.string().regex(new RegExp("^[0-9a-f]{32}$")), name: z.string().min(1).max(64) });
export type ComputerPassRequest = z.infer<typeof ComputerPassRequest>;

export const ComputerState = z.enum(["connecting", "connected", "away"]);
export type ComputerState = z.infer<typeof ComputerState>;

export const ComputersArgs = z.object({});
export type ComputersArgs = z.infer<typeof ComputersArgs>;

export const ConfigArgs = z.object({});
export type ConfigArgs = z.infer<typeof ConfigArgs>;

export const ConfigFields = z.object({ mistakeCount: z.number().int().min(0).max(9007199254740991), unread: z.boolean(), waitingCount: z.number().int().min(0).max(9007199254740991) });
export type ConfigFields = z.infer<typeof ConfigFields>;

export const ConfigFile = z.object({ found: z.boolean(), path: z.string() });
export type ConfigFile = z.infer<typeof ConfigFile>;

export const ConfigMistake = z.object({ id: z.string(), line: z.number().int().min(0).max(9007199254740991).nullable(), setting: z.string().nullable() });
export type ConfigMistake = z.infer<typeof ConfigMistake>;

export const ConfigWaiting = z.object({ id: z.string(), setting: z.string() });
export type ConfigWaiting = z.infer<typeof ConfigWaiting>;

export const ConfirmPluginRequest = z.object({ fingerprint: z.string().regex(new RegExp("^[0-9a-f]{64}$")) });
export type ConfirmPluginRequest = z.infer<typeof ConfirmPluginRequest>;

export const ConnectComputerRequest = z.object({ name: z.string().min(1).max(64).refine(checks.nameInACommand, checks.nameInACommand.message), ssh: z.string().regex(new RegExp("^(?:ssh:\\/\\/(?:[A-Za-z0-9_\\.][A-Za-z0-9_\\.-]*@)?[A-Za-z0-9_\\.:\\[][A-Za-z0-9_\\.:\\[\\]-]*|(?:[A-Za-z0-9_\\.][A-Za-z0-9_\\.-]*@)?[A-Za-z0-9_\\.:\\[][A-Za-z0-9_\\.:\\[\\]%-]*)$")) });
export type ConnectComputerRequest = z.infer<typeof ConnectComputerRequest>;

export const ConnectLauncherRequest = z.object({ digest: z.string().regex(new RegExp("^[0-9a-f]{64}$")) });
export type ConnectLauncherRequest = z.infer<typeof ConnectLauncherRequest>;

export const ConnectState = z.enum(["connecting", "failed", "none", "connected"]);
export type ConnectState = z.infer<typeof ConnectState>;

export const CreateProjectRequest = z.object({ folder: z.string(), idempotencyKey: z.string().min(1).max(200), name: z.string(), prefix: z.string().regex(new RegExp("^[A-Za-z]{2,4}$")).optional(), worktrees: z.boolean().optional() });
export type CreateProjectRequest = z.infer<typeof CreateProjectRequest>;

export const DaemonHolderStats = z.object({ engineBytes: z.number().int().min(0).max(9007199254740991), engineResets: z.number().int().min(0).max(9007199254740991).optional(), historyLines: z.number().int().min(0).max(9007199254740991), ringBytes: z.number().int().min(0).max(9007199254740991), rss: z.number().int().min(0).max(9007199254740991).nullable() });
export type DaemonHolderStats = z.infer<typeof DaemonHolderStats>;

export const DaemonStarted = z.object({ names: z.array(z.string()), program: z.string().optional(), settings: z.record(z.string(), z.string()) });
export type DaemonStarted = z.infer<typeof DaemonStarted>;

export const DatabaseFit = z.enum(["new", "opens", "changes", "tooNew"]);
export type DatabaseFit = z.infer<typeof DatabaseFit>;

export const DefaultAgentNameResponse = z.object({ name: z.string(), project: z.string() });
export type DefaultAgentNameResponse = z.infer<typeof DefaultAgentNameResponse>;

export const DenialReason = z.string().min(1).max(2000).refine(checks.denialReason, checks.denialReason.message);
export type DenialReason = z.infer<typeof DenialReason>;

export const DeviceKind = z.enum(["browser", "computer"]);
export type DeviceKind = z.infer<typeof DeviceKind>;

export const Effort = z.string().regex(new RegExp("^[A-Za-z0-9][A-Za-z0-9\\._-]{0,39}$"), { message: "an effort is 1 to 40 letters, digits, '.', '_' or '-', and starts with a letter or digit" });
export type Effort = z.infer<typeof Effort>;

export const EndedReason = z.enum(["evicted_slow", "disconnected"]);
export type EndedReason = z.infer<typeof EndedReason>;

export const EnvRefreshRequest = z.object({ env: z.record(z.string(), z.string()) });
export type EnvRefreshRequest = z.infer<typeof EnvRefreshRequest>;

export const EnvRefreshResponse = z.object({ capturedAt: z.string(), kept: z.number().int().min(0).max(9007199254740991), refused: z.array(z.string()), removed: z.record(z.string(), z.number().int().min(0).max(9007199254740991)), shell: z.string(), unchanged: z.array(z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$"))) });
export type EnvRefreshResponse = z.infer<typeof EnvRefreshResponse>;

export const EnvSource = z.enum(["start", "refresh"]);
export type EnvSource = z.infer<typeof EnvSource>;

export const EnvironmentKind = z.enum(["local", "opencode-server"]);
export type EnvironmentKind = z.infer<typeof EnvironmentKind>;

export const ErrorCode = z.enum(["invalid_request", "unsupported", "launch_failed", "conflict", "stale_generation", "not_resumable", "unavailable", "server_unconfirmed", "needs_restart", "busy", "not_found", "origin_not_allowed", "host_not_allowed", "forbidden", "unpaired", "pass_expired", "pairing_failed", "rate_limited", "terminal_limit", "launcher_changed", "not_connected"]);
export type ErrorCode = z.infer<typeof ErrorCode>;

export const EscalateResponse = z.object({ attentionId: z.string().regex(new RegExp("^attn_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")) });
export type EscalateResponse = z.infer<typeof EscalateResponse>;

export const EventId = z.number().int().min(1).max(9007199254740991);
export type EventId = z.infer<typeof EventId>;

export const EventStreamQuery = z.object({ after: z.string().regex(new RegExp("^\\d+$")), epoch: z.string().min(1) });
export type EventStreamQuery = z.infer<typeof EventStreamQuery>;

export const ExitStatus = z.discriminatedUnion("type", [z.object({ code: z.number().int().min(-9007199254740991).max(9007199254740991), type: z.literal("exited") }), z.object({ signal: z.string(), type: z.literal("signalled") }), z.object({ type: z.literal("unknown") })]);
export type ExitStatus = z.infer<typeof ExitStatus>;

export const ExternalRefKind = z.enum(["claude-session", "codex-thread", "opencode-session"]);
export type ExternalRefKind = z.infer<typeof ExternalRefKind>;

export const FieldRefused = z.object({ field: z.string(), message: z.string() });
export type FieldRefused = z.infer<typeof FieldRefused>;

export const FileChange = z.enum(["added", "deleted", "modified", "renamed"]);
export type FileChange = z.infer<typeof FileChange>;

export const FileTicketResponse = z.object({ ticket: z.string() });
export type FileTicketResponse = z.infer<typeof FileTicketResponse>;

export const FilledIn = z.enum(["folder", "name", "worktree", "repository", "branch", "start"]);
export type FilledIn = z.infer<typeof FilledIn>;

export const FinishNoteText = z.string().max(20000).refine(checks.noteText, checks.noteText.message);
export type FinishNoteText = z.infer<typeof FinishNoteText>;

export const Finisher = z.object({ agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable() });
export type Finisher = z.infer<typeof Finisher>;

export const FolderTask = z.object({ id: z.string().regex(new RegExp("^task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), shortId: z.string().regex(new RegExp("^[A-Z]{1,4}-[1-9][0-9]{0,8}$")).optional(), title: z.string() });
export type FolderTask = z.infer<typeof FolderTask>;

export const ForgetProjectRequest = z.object({ idempotencyKey: z.string().min(1).max(200) });
export type ForgetProjectRequest = z.infer<typeof ForgetProjectRequest>;

export const GoneReason = z.enum(["unknown_view", "bad_args", "not_found", "unavailable", "too_large"]);
export type GoneReason = z.infer<typeof GoneReason>;

export const HarnessId = z.enum(["claude-code", "codex", "opencode"]);
export type HarnessId = z.infer<typeof HarnessId>;

export const HealthStatus = z.enum(["ok"]);
export type HealthStatus = z.infer<typeof HealthStatus>;

export const HolderAlternate = z.object({ offset: z.number().int().min(0).max(9007199254740991), on: z.boolean() });
export type HolderAlternate = z.infer<typeof HolderAlternate>;

export const HolderArgv = z.array(z.string().refine(checks.wellFormed, checks.wellFormed.message)).min(1);
export type HolderArgv = z.infer<typeof HolderArgv>;

export const HolderContainment = z.object({ memoryMax: z.number().int().min(0).max(9007199254740991).optional(), swapMax: z.number().int().min(0).max(9007199254740991).optional() });
export type HolderContainment = z.infer<typeof HolderContainment>;

export const HolderEnv = z.preprocess(checks.refusingOwnProto, z.record(z.string().regex(new RegExp("^(?!(?:__proto__)$)")).refine(checks.wellFormed, checks.wellFormed.message), z.string().refine(checks.wellFormed, checks.wellFormed.message)));
export type HolderEnv = z.infer<typeof HolderEnv>;

export const HolderExitCode = z.number().int().min(-9007199254740991).max(9007199254740991);
export type HolderExitCode = z.infer<typeof HolderExitCode>;

export const HolderForeground = z.object({ childPid: z.number().int().min(1).max(9007199254740991), childStart: z.number().int().min(0).max(9007199254740991), pgid: z.number().int().min(1).max(9007199254740991), pgidStart: z.number().int().min(0).max(9007199254740991) });
export type HolderForeground = z.infer<typeof HolderForeground>;

export const HolderGap = z.object({ from: z.number().int().min(0).max(9007199254740991), to: z.number().int().min(0).max(9007199254740991) });
export type HolderGap = z.infer<typeof HolderGap>;

export const HolderOk = z.object({ request: z.string().refine(checks.wellFormed, checks.wellFormed.message) });
export type HolderOk = z.infer<typeof HolderOk>;

export const HolderPalette = z.object({ ansi: z.array(z.array(z.number().int().min(0).max(255)).min(3).max(3)).min(16).max(16), background: z.array(z.number().int().min(0).max(255)).min(3).max(3), text: z.array(z.number().int().min(0).max(255)).min(3).max(3) });
export type HolderPalette = z.infer<typeof HolderPalette>;

export const HolderPasteRequest = z.object({ brackets: z.boolean(), generation: z.number().int().min(0).max(9007199254740991), text: z.string().refine(checks.wellFormed, checks.wellFormed.message).refine(checks.noControl, checks.noControl.message) }).refine(checks.unmarkedPasteIsAscii, checks.unmarkedPasteIsAscii.message);
export type HolderPasteRequest = z.infer<typeof HolderPasteRequest>;

export const HolderProtocolVersion = z.string().regex(new RegExp("^[0-9]+\\.[0-9]+$"));
export type HolderProtocolVersion = z.infer<typeof HolderProtocolVersion>;

export const HolderRequestName = z.enum(["hello", "snapshot", "subscribe", "input", "resize", "stats", "close", "signal", "foreground", "respawn", "set-tags", "set-theme", "paste", "screen"]);
export type HolderRequestName = z.infer<typeof HolderRequestName>;

export const HolderResized = z.object({ cols: z.number().int().min(0).max(1000), offset: z.number().int().min(0).max(9007199254740991), rows: z.number().int().min(0).max(1000) });
export type HolderResized = z.infer<typeof HolderResized>;

export const HolderRespawned = z.object({ childPid: z.number().int().min(1).max(9007199254740991), childStart: z.number().int().min(0).max(9007199254740991), generation: z.number().int().min(0).max(9007199254740991), scrolled: z.number().int().min(0).max(1000).optional() });
export type HolderRespawned = z.infer<typeof HolderRespawned>;

export const HolderScreen = z.object({ history: z.number().int().min(0).max(9007199254740991), text: z.string().refine(checks.wellFormed, checks.wellFormed.message).refine(checks.screenText, checks.screenText.message) });
export type HolderScreen = z.infer<typeof HolderScreen>;

export const HolderScreenRequest = z.object({ history: z.number().int().min(0).max(9007199254740991) });
export type HolderScreenRequest = z.infer<typeof HolderScreenRequest>;

export const HolderSignal = z.enum(["SIGINT", "SIGTERM", "SIGHUP", "SIGKILL"]);
export type HolderSignal = z.infer<typeof HolderSignal>;

export const HolderSize = z.object({ cols: z.number().int().min(0).max(1000), rows: z.number().int().min(0).max(1000) });
export type HolderSize = z.infer<typeof HolderSize>;

export const HolderStats = z.object({ engineBytes: z.number().int().min(0).max(9007199254740991), engineResets: z.number().int().min(0).max(9007199254740991).optional(), historyLines: z.number().int().min(0).max(9007199254740991), ringBytes: z.number().int().min(0).max(9007199254740991), rss: z.number().int().min(0).max(9007199254740991).nullable() });
export type HolderStats = z.infer<typeof HolderStats>;

export const HolderSubscribeFrom = z.object({ generation: z.number().int().min(0).max(9007199254740991), offset: z.number().int().min(0).max(9007199254740991) });
export type HolderSubscribeFrom = z.infer<typeof HolderSubscribeFrom>;

export const HolderTags = z.preprocess(checks.refusingOwnProto, z.record(z.string().min(1).regex(new RegExp("^(?!(?:__proto__|constructor|prototype)$)")).refine(checks.wellFormed, checks.wellFormed.message).refine(checks.utf8AtMost64Bytes, checks.utf8AtMost64Bytes.message), z.string().refine(checks.wellFormed, checks.wellFormed.message).refine(checks.utf8AtMost1024Bytes, checks.utf8AtMost1024Bytes.message)));
export type HolderTags = z.infer<typeof HolderTags>;

export const HolderTerminalId = z.string().regex(new RegExp("^[A-Za-z0-9_-]{1,64}$"));
export type HolderTerminalId = z.infer<typeof HolderTerminalId>;

export const HolderTheme = z.enum(["light", "dark"]);
export type HolderTheme = z.infer<typeof HolderTheme>;

export const HolderTitle = z.object({ offset: z.number().int().min(0).max(9007199254740991), text: z.string().refine(checks.wellFormed, checks.wellFormed.message) });
export type HolderTitle = z.infer<typeof HolderTitle>;

export const HolderVersions = z.array(z.string().refine(checks.wellFormed, checks.wellFormed.message).refine(checks.utf8AtMost32Bytes, checks.utf8AtMost32Bytes.message)).min(1).max(16);
export type HolderVersions = z.infer<typeof HolderVersions>;

export const HookClient = z.object({ fallback: z.boolean(), path: z.string() });
export type HookClient = z.infer<typeof HookClient>;

export const HookEvent = z.string().min(1);
export type HookEvent = z.infer<typeof HookEvent>;

export const HostPtys = z.object({ exact: z.boolean(), max: z.number().int().min(1).max(9007199254740991), used: z.number().int().min(0).max(9007199254740991) });
export type HostPtys = z.infer<typeof HostPtys>;

export const IdempotencyKey = z.string().min(1, { message: "idempotencyKey is 1 to 200 characters, and doesn't start with layer:" }).max(200, { message: "idempotencyKey is 1 to 200 characters, and doesn't start with layer:" }).regex(new RegExp("^(?!layer:)"), { message: "idempotencyKey is 1 to 200 characters, and doesn't start with layer:" });
export type IdempotencyKey = z.infer<typeof IdempotencyKey>;

export const InstalledBy = z.enum(["bazhen", "homebrew", "npm", "cargo", "archive"]);
export type InstalledBy = z.infer<typeof InstalledBy>;

export const KeyBindingRow = z.object({ chords: z.array(z.string().max(64)).max(4), id: z.string().max(64) });
export type KeyBindingRow = z.infer<typeof KeyBindingRow>;

export const KeyProblemRow = z.object({ id: z.string(), key: z.string(), problem: z.string() });
export type KeyProblemRow = z.infer<typeof KeyProblemRow>;

export const KeyTextRow = z.object({ id: z.string().max(64), text: z.string().max(256).nullable() });
export type KeyTextRow = z.infer<typeof KeyTextRow>;

export const KeysArgs = z.object({});
export type KeysArgs = z.infer<typeof KeysArgs>;

export const KeysFields = z.object({ keysFileLeft: z.boolean().default(false), problemCount: z.number().int().min(0).max(9007199254740991) });
export type KeysFields = z.infer<typeof KeysFields>;

export const KeysProblem = z.object({ key: z.string(), problem: z.string() });
export type KeysProblem = z.infer<typeof KeysProblem>;

export const Labels = z.record(z.string().regex(new RegExp("^[A-Za-z0-9\\._-]{1,64}$"), { message: "a label's key or value is 1 to 64 letters, digits, '.', '_' or '-'" }), z.string().regex(new RegExp("^[A-Za-z0-9\\._-]{1,64}$"), { message: "a label's key or value is 1 to 64 letters, digits, '.', '_' or '-'" }));
export type Labels = z.infer<typeof Labels>;

export const LaunchInstructions = z.enum(["none"]);
export type LaunchInstructions = z.infer<typeof LaunchInstructions>;

export const LauncherName = z.string().regex(new RegExp("^[a-z0-9][a-z0-9-]{0,31}$"), { message: "a launcher's name is 1 to 32 of a-z, 0-9 and -, and starts with a letter or digit" });
export type LauncherName = z.infer<typeof LauncherName>;

export const LauncherStarted = z.enum(["yes", "no", "changed"]);
export type LauncherStarted = z.infer<typeof LauncherStarted>;

export const LinkChip = z.object({ labelCount: z.number().int().min(0).max(9007199254740991), labels: z.array(z.object({ text: z.string(), tone: z.enum(["neutral", "accent", "positive", "caution", "attention", "danger"]) })).max(3), name: z.string() });
export type LinkChip = z.infer<typeof LinkChip>;

export const LinkTaskRequest = z.object({ address: z.string().min(1).max(1000), idempotencyKey: z.string().min(1).max(200), labels: z.array(z.object({ text: z.string().min(1).max(40), tone: z.enum(["neutral", "accent", "positive", "caution", "attention", "danger"]).optional() })).max(10).optional(), name: z.string().min(1).max(40).optional(), remove: z.boolean().optional() });
export type LinkTaskRequest = z.infer<typeof LinkTaskRequest>;

export const LinksScriptAnswer = z.object({ id: z.string().regex(new RegExp("^link_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), labels: z.array(z.object({ text: z.string().min(1).max(40), tone: z.enum(["neutral", "accent", "positive", "caution", "attention", "danger"]).optional() })).max(10).optional(), name: z.string().min(1).max(40).nullable().optional() });
export type LinksScriptAnswer = z.infer<typeof LinksScriptAnswer>;

export const ListedSkill = z.object({ description: z.string(), folder: z.string(), name: z.string() });
export type ListedSkill = z.infer<typeof ListedSkill>;

export const ListedWorktree = z.object({ branch: z.string().optional(), folder: z.string(), keeps: z.array(z.string()), name: z.string(), repository: z.string().optional() });
export type ListedWorktree = z.infer<typeof ListedWorktree>;

export const Looking = z.enum(["never", "off", "on"]);
export type Looking = z.infer<typeof Looking>;

export const MadePageRunEnd = z.enum(["made", "failed", "none_since_start"]);
export type MadePageRunEnd = z.infer<typeof MadePageRunEnd>;

export const MailboxState = z.enum(["queued", "offered", "emitted", "seen", "queued_in_codex", "delivered", "undeliverable"]);
export type MailboxState = z.infer<typeof MailboxState>;

export const MemoryCap = z.object({ asked: z.string(), bytes: z.number().int().min(0).max(9007199254740991).nullable() });
export type MemoryCap = z.infer<typeof MemoryCap>;

export const MessageBody = z.string().min(1).max(20000).refine(checks.messageText, checks.messageText.message);
export type MessageBody = z.infer<typeof MessageBody>;

export const MessageCondition = z.enum(["settled", "arrived"]);
export type MessageCondition = z.infer<typeof MessageCondition>;

export const ModelName = z.string().regex(new RegExp("^[A-Za-z0-9][A-Za-z0-9\\._:/\\[\\]-]{0,99}$"), { message: "a model is 1 to 100 letters, digits, '.', '_', ':', '/', '-', '[' or ']', and starts with a letter or digit" });
export type ModelName = z.infer<typeof ModelName>;

export const MoveProjectRequest = z.object({ before: z.string().regex(new RegExp("^proj_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).optional(), idempotencyKey: z.string().min(1).max(200) });
export type MoveProjectRequest = z.infer<typeof MoveProjectRequest>;

export const NameOrNone = z.union([z.string().min(1), z.object({ none: z.literal(true) })]);
export type NameOrNone = z.infer<typeof NameOrNone>;

export const NeedSource = z.enum(["attention", "notice"]);
export type NeedSource = z.infer<typeof NeedSource>;

export const NeedsRestart = z.object({ holderPid: z.number().int().min(1).max(9007199254740991).nullable(), served: z.boolean().default(false) });
export type NeedsRestart = z.infer<typeof NeedsRestart>;

export const NeedsYouArgs = z.object({ closed: z.number().int().min(0).max(100).refine(checks.listStep, checks.listStep.message).default(0) });
export type NeedsYouArgs = z.infer<typeof NeedsYouArgs>;

export const NewTaskBrief = z.string().min(1).max(20000).refine(checks.briefText, checks.briefText.message);
export type NewTaskBrief = z.infer<typeof NewTaskBrief>;

export const NewTaskTitle = z.string().trim().min(1).max(200).refine(checks.newTaskTitle, checks.newTaskTitle.message);
export type NewTaskTitle = z.infer<typeof NewTaskTitle>;

export const NewerVersion = z.object({ command: z.string().optional(), page: z.string(), version: z.string() });
export type NewerVersion = z.infer<typeof NewerVersion>;

export const NotebookRowFile = z.object({ bytes: z.number().int().min(0).max(9007199254740991), modifiedAt: z.string().regex(new RegExp("^(?:(?:\\d\\d[2468][048]|\\d\\d[13579][26]|\\d\\d0[48]|[02468][048]00|[13579][26]00)-02-29|\\d{4}-(?:(?:0[13578]|1[02])-(?:0[1-9]|[12]\\d|3[01])|(?:0[469]|11)-(?:0[1-9]|[12]\\d|30)|(?:02)-(?:0[1-9]|1\\d|2[0-8])))T(?:(?:[01]\\d|2[0-3]):[0-5]\\d:[0-5]\\d(?:\\.\\d+)?(?:Z))$")) });
export type NotebookRowFile = z.infer<typeof NotebookRowFile>;

export const NotebookRowKind = z.enum(["folder", "leftOut", "file"]);
export type NotebookRowKind = z.infer<typeof NotebookRowKind>;

export const NoticeAction = z.enum(["dismiss"]);
export type NoticeAction = z.infer<typeof NoticeAction>;

export const NoticeCloseReason = z.enum(["dismissed", "revoked"]);
export type NoticeCloseReason = z.infer<typeof NoticeCloseReason>;

export const NoticeCloser = z.enum(["owner-socket", "owner-loopback", "paired-device", "revoke"]);
export type NoticeCloser = z.infer<typeof NoticeCloser>;

export const NoticeDevice = z.object({ address: z.string().nullable(), id: z.string().regex(new RegExp("^dev_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), name: z.string(), origin: z.string() });
export type NoticeDevice = z.infer<typeof NoticeDevice>;

export const NoticeReopener = z.enum(["owner-socket", "owner-loopback"]);
export type NoticeReopener = z.infer<typeof NoticeReopener>;

export const NoticeState = z.enum(["open", "closed"]);
export type NoticeState = z.infer<typeof NoticeState>;

export const Notifications = z.object({ desktop: z.boolean() });
export type Notifications = z.infer<typeof Notifications>;

export const ObservedDirection = z.enum(["sent", "received"]);
export type ObservedDirection = z.infer<typeof ObservedDirection>;

export const ObservedTextResponse = z.object({ cut: z.boolean(), text: z.string() });
export type ObservedTextResponse = z.infer<typeof ObservedTextResponse>;

export const OfferToken = z.string().regex(new RegExp("^msg_[0-9a-f]{32}-[0-9a-z]{1,32}$"));
export type OfferToken = z.infer<typeof OfferToken>;

export const OpenBelowRow = z.object({ id: z.string().regex(new RegExp("^task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), shortId: z.string().regex(new RegExp("^[A-Z]{1,4}-[1-9][0-9]{0,8}$")).nullable(), title: z.string() });
export type OpenBelowRow = z.infer<typeof OpenBelowRow>;

export const OpenNotebookRequest = z.object({ address: z.string().min(1).max(12288), idempotencyKey: z.string().min(1).max(200) });
export type OpenNotebookRequest = z.infer<typeof OpenNotebookRequest>;

export const OpenNotebookResponse = z.object({ kept: z.boolean() });
export type OpenNotebookResponse = z.infer<typeof OpenNotebookResponse>;

export const OriginsFrom = z.enum(["BAZHEN_EXTERNAL_ORIGINS", "config"]);
export type OriginsFrom = z.infer<typeof OriginsFrom>;

export const OwnComputerName = z.string().trim().min(1).max(64).refine(checks.ownComputerName, checks.ownComputerName.message);
export type OwnComputerName = z.infer<typeof OwnComputerName>;

export const PageAnswer = z.object({ pick: z.string().optional(), shown: z.string(), words: z.string().optional() });
export type PageAnswer = z.infer<typeof PageAnswer>;

export const PageMistake = z.object({ number: z.number().int().min(1).nullable(), question: z.string().nullable(), says: z.string() });
export type PageMistake = z.infer<typeof PageMistake>;

export const PageOption = z.object({ label: z.string(), recommended: z.boolean(), why: z.string().nullable() });
export type PageOption = z.infer<typeof PageOption>;

export const PageQuestion = z.object({ agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), answered: z.array(z.string()), attentionId: z.string().regex(new RegExp("^attn_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")) });
export type PageQuestion = z.infer<typeof PageQuestion>;

export const PairRequest = z.object({ code: z.string().max(32), name: z.string().max(64).optional() });
export type PairRequest = z.infer<typeof PairRequest>;

export const PairResponse = z.object({ deviceId: z.string().regex(new RegExp("^dev_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), name: z.string() });
export type PairResponse = z.infer<typeof PairResponse>;

export const PartOf = z.enum(["shared", "preset", "folder", "own"]);
export type PartOf = z.infer<typeof PartOf>;

export const PassResponse = z.object({ expiresInMs: z.number().int().min(0).max(4294967295), pass: z.string() });
export type PassResponse = z.infer<typeof PassResponse>;

export const PastSessionId = z.string().regex(new RegExp("^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$"), { message: "a past session is named by its id, a UUID in lowercase hex with its dashes" });
export type PastSessionId = z.infer<typeof PastSessionId>;

export const PermissionMode = z.enum(["ask", "acceptEdits", "plan", "auto", "readOnly"]);
export type PermissionMode = z.infer<typeof PermissionMode>;

export const PinNotebookRequest = z.object({ address: z.string().min(1).max(12288), idempotencyKey: z.string().min(1).max(200), pinned: z.boolean() });
export type PinNotebookRequest = z.infer<typeof PinNotebookRequest>;

export const PinNotebookResponse = z.object({ pinned: z.boolean() });
export type PinNotebookResponse = z.infer<typeof PinNotebookResponse>;

export const PluginChanged = z.enum(["files", "folder", "leads_to", "pages"]);
export type PluginChanged = z.infer<typeof PluginChanged>;

export const PluginFile = z.object({ isProgram: z.boolean(), path: z.string(), text: z.string() });
export type PluginFile = z.infer<typeof PluginFile>;

export const PluginPageMaker = z.object({ page: z.string(), plugin: z.string() });
export type PluginPageMaker = z.infer<typeof PluginPageMaker>;

export const PluginPart = z.object({ name: z.string(), run: z.string(), timeLimitSeconds: z.number().int().min(0).max(4294967295) });
export type PluginPart = z.infer<typeof PluginPart>;

export const PluginState = z.enum(["waiting", "confirmed", "changed", "missing", "unusable", "stopped"]);
export type PluginState = z.infer<typeof PluginState>;

export const PluginsArgs = z.object({});
export type PluginsArgs = z.infer<typeof PluginsArgs>;

export const PluginsFields = z.object({ more: z.number().int().min(0).max(4294967295), problems: z.array(z.string()) });
export type PluginsFields = z.infer<typeof PluginsFields>;

export const PrefixArgs = z.object({ name: z.string() });
export type PrefixArgs = z.infer<typeof PrefixArgs>;

export const PrefixFields = z.object({ prefix: z.string().optional() });
export type PrefixFields = z.infer<typeof PrefixFields>;

export const PrefixLists = z.object({});
export type PrefixLists = z.infer<typeof PrefixLists>;

export const Preset = z.string().regex(new RegExp("^[a-z][a-z0-9-]{0,31}$"));
export type Preset = z.infer<typeof Preset>;

export const PresetProblem = z.object({ file: z.string(), problem: z.string() });
export type PresetProblem = z.infer<typeof PresetProblem>;

export const PresetSource = z.enum(["builtin", "user"]);
export type PresetSource = z.infer<typeof PresetSource>;

export const ProjectCommandResponse = z.object({ eventIds: z.array(z.number().int().min(0).max(9007199254740991)), folder: z.string(), name: z.string(), prefix: z.string().optional(), projectId: z.string(), worktrees: z.boolean().default(true) });
export type ProjectCommandResponse = z.infer<typeof ProjectCommandResponse>;

export const ProjectRow = z.object({ createdAt: z.string().regex(new RegExp("^(?:(?:\\d\\d[2468][048]|\\d\\d[13579][26]|\\d\\d0[48]|[02468][048]00|[13579][26]00)-02-29|\\d{4}-(?:(?:0[13578]|1[02])-(?:0[1-9]|[12]\\d|3[01])|(?:0[469]|11)-(?:0[1-9]|[12]\\d|30)|(?:02)-(?:0[1-9]|1\\d|2[0-8])))T(?:(?:[01]\\d|2[0-3]):[0-5]\\d:[0-5]\\d(?:\\.\\d+)?(?:Z))$")), folder: z.string(), id: z.string().regex(new RegExp("^proj_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), name: z.string(), prefix: z.string().optional(), worktrees: z.boolean().default(true) });
export type ProjectRow = z.infer<typeof ProjectRow>;

export const ProjectsArgs = z.object({});
export type ProjectsArgs = z.infer<typeof ProjectsArgs>;

export const ProjectsFields = z.object({ home: z.string().optional(), projectCount: z.number().int().min(0).max(9007199254740991) });
export type ProjectsFields = z.infer<typeof ProjectsFields>;

export const ProtocolVersion = z.string().regex(new RegExp("^[0-9]+\\.[0-9]+$"));
export type ProtocolVersion = z.infer<typeof ProtocolVersion>;

export const ReadySign = z.enum(["claude_hook", "codex_title", "opencode_starter"]);
export type ReadySign = z.infer<typeof ReadySign>;

export const RecentFoldersArgs = z.object({ shown: z.number().int().min(0).max(100).refine(checks.listStep, checks.listStep.message).default(20) });
export type RecentFoldersArgs = z.infer<typeof RecentFoldersArgs>;

export const RecentFoldersFields = z.object({ folderCount: z.number().int().min(0).max(9007199254740991), tooLongCount: z.number().int().min(0).max(9007199254740991) });
export type RecentFoldersFields = z.infer<typeof RecentFoldersFields>;

export const Refusing = z.enum(["budget", "host"]);
export type Refusing = z.infer<typeof Refusing>;

export const RelaunchRejectedReason = z.enum(["not_resumable", "terminal_exists", "harness_refused", "unavailable", "daemon_restart"]);
export type RelaunchRejectedReason = z.infer<typeof RelaunchRejectedReason>;

export const ReloadConfigResponse = z.object({ applied: z.boolean() });
export type ReloadConfigResponse = z.infer<typeof ReloadConfigResponse>;

export const ReminderText = z.discriminatedUnion("kind", [z.object({ kind: z.literal("sent"), text: z.string() }), z.object({ kind: z.literal("off") }), z.object({ kind: z.literal("unusable"), why: z.string() })]);
export type ReminderText = z.infer<typeof ReminderText>;

export const RemoteGreeting = z.object({ daemonId: z.string().regex(new RegExp("^host_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), name: z.string().optional(), port: z.number().int().min(0).max(65535), version: z.string() });
export type RemoteGreeting = z.infer<typeof RemoteGreeting>;

export const RemoteRefusal = z.object({ code: z.string(), message: z.string() });
export type RemoteRefusal = z.infer<typeof RemoteRefusal>;

export const RemoteStart = z.object({ folder: z.string().max(4096).regex(new RegExp("^\\/.*")).optional(), session: z.string().regex(new RegExp("^[0-9A-Za-z_]{1,128}$")).optional() });
export type RemoteStart = z.infer<typeof RemoteStart>;

export const RemoteWork = z.object({ box: z.string().min(1).optional(), folder: z.string().min(1), session: z.string().min(1).optional() });
export type RemoteWork = z.infer<typeof RemoteWork>;

export const RemoveWorktreeRequest = z.object({ force: z.boolean().optional() });
export type RemoveWorktreeRequest = z.infer<typeof RemoveWorktreeRequest>;

export const RemoveWorktreeResponse = z.object({ kept: z.array(z.string()), removed: z.array(z.string()) });
export type RemoveWorktreeResponse = z.infer<typeof RemoveWorktreeResponse>;

export const ReopenTaskRequest = z.object({ idempotencyKey: z.string().min(1).max(200), note: z.string().optional() });
export type ReopenTaskRequest = z.infer<typeof ReopenTaskRequest>;

export const ReopenTaskResponse = z.object({ assignmentId: z.string().regex(new RegExp("^asgn_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).optional(), eventIds: z.array(z.number().int().min(0).max(9007199254740991)), preset: z.string().optional() });
export type ReopenTaskResponse = z.infer<typeof ReopenTaskResponse>;

export const RequeueReason = z.enum(["not_written", "daemon_restart", "session_started", "stop_failed", "interrupted", "not_seen"]);
export type RequeueReason = z.infer<typeof RequeueReason>;

export const ResetReason = z.enum(["stale", "foreign"]);
export type ResetReason = z.infer<typeof ResetReason>;

export const RespawnRejectedReason = z.enum(["not_resumable", "no_terminal", "terminal_changed", "harness_refused", "unavailable", "daemon_restart"]);
export type RespawnRejectedReason = z.infer<typeof RespawnRejectedReason>;

export const RestartResponse = z.object({});
export type RestartResponse = z.infer<typeof RestartResponse>;

export const Resumes = z.object({ attachmentId: z.string().regex(new RegExp("^att_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), token: z.string().max(64) });
export type Resumes = z.infer<typeof Resumes>;

export const RevokeDeviceResponse = z.object({});
export type RevokeDeviceResponse = z.infer<typeof RevokeDeviceResponse>;

export const RuntimeRefPayload = z.object({ locator: z.record(z.string(), z.string()), runtime: z.string() });
export type RuntimeRefPayload = z.infer<typeof RuntimeRefPayload>;

export const RuntimeReportState = z.enum(["healthy", "unreachable", "not-running"]);
export type RuntimeReportState = z.infer<typeof RuntimeReportState>;

export const SearchCounts = z.object({ apart: z.number().int().min(0).max(9007199254740991), heading: z.number().int().min(0).max(9007199254740991), text: z.number().int().min(0).max(9007199254740991) });
export type SearchCounts = z.infer<typeof SearchCounts>;

export const SearchElsewhere = z.object({ count: z.number().int().min(0).max(9007199254740991), project: z.string().nullable() });
export type SearchElsewhere = z.infer<typeof SearchElsewhere>;

export const SearchFile = z.object({ address: z.string(), kept: z.boolean(), modifiedAt: z.string().regex(new RegExp("^(?:(?:\\d\\d[2468][048]|\\d\\d[13579][26]|\\d\\d0[48]|[02468][048]00|[13579][26]00)-02-29|\\d{4}-(?:(?:0[13578]|1[02])-(?:0[1-9]|[12]\\d|3[01])|(?:0[469]|11)-(?:0[1-9]|[12]\\d|30)|(?:02)-(?:0[1-9]|1\\d|2[0-8])))T(?:(?:[01]\\d|2[0-3]):[0-5]\\d:[0-5]\\d(?:\\.\\d+)?(?:Z))$")), path: z.string(), says: z.string().nullable() });
export type SearchFile = z.infer<typeof SearchFile>;

export const SearchNamed = z.enum(["task", "folder", "file"]);
export type SearchNamed = z.infer<typeof SearchNamed>;

export const SearchPart = z.enum(["heading", "text", "apart"]);
export type SearchPart = z.infer<typeof SearchPart>;

export const SearchStands = z.enum(["held", "available", "put_off", "done", "cancelled"]);
export type SearchStands = z.infer<typeof SearchStands>;

export const ServerDown = z.object({ starting: z.boolean(), why: z.string() });
export type ServerDown = z.infer<typeof ServerDown>;

export const SetAgentNotesFolderRequest = z.object({ folder: z.string().min(1).max(200).nullable(), idempotencyKey: z.string().min(1).max(200) });
export type SetAgentNotesFolderRequest = z.infer<typeof SetAgentNotesFolderRequest>;

export const SetProjectRequest = z.object({ folder: z.string().optional(), idempotencyKey: z.string().min(1).max(200), prefix: z.string().optional(), worktrees: z.boolean().optional() });
export type SetProjectRequest = z.infer<typeof SetProjectRequest>;

export const SetProjectWorktreesRequest = z.object({ idempotencyKey: z.string().min(1).max(200), worktrees: z.boolean() });
export type SetProjectWorktreesRequest = z.infer<typeof SetProjectWorktreesRequest>;

export const SetTaskRequest = z.object({ idempotencyKey: z.string().min(1).max(200), putOff: z.boolean().optional(), waitsOn: z.array(z.string().regex(new RegExp("^task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$|^[A-Za-z]{1,4}-[1-9][0-9]{0,8}$"))).max(20).optional() });
export type SetTaskRequest = z.infer<typeof SetTaskRequest>;

export const ShellArgs = z.object({ id: z.string().regex(new RegExp("^term_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")) });
export type ShellArgs = z.infer<typeof ShellArgs>;

export const ShellCommand = z.enum(["close", "restart", "rename", "unlink"]);
export type ShellCommand = z.infer<typeof ShellCommand>;

export const ShellCommandLine = z.string().min(1).refine(checks.commandLineInHistory, checks.commandLineInHistory.message).refine(checks.commandLineShowable, checks.commandLineShowable.message).refine(checks.commandLineVisible, checks.commandLineVisible.message).refine(checks.commandLineBytes, checks.commandLineBytes.message);
export type ShellCommandLine = z.infer<typeof ShellCommandLine>;

export const ShellCondition = z.enum(["creating", "running", "exited", "unknown", "lost", "closing", "closed", "failed", "ended"]);
export type ShellCondition = z.infer<typeof ShellCondition>;

export const ShellCount = z.object({ busy: z.number().int().min(0).max(4294967295), total: z.number().int().min(0).max(4294967295) });
export type ShellCount = z.infer<typeof ShellCount>;

export const ShellDecline = z.object({ token: z.string().min(1).max(128) });
export type ShellDecline = z.infer<typeof ShellDecline>;

export const ShellFolder = z.object({ id: z.string(), label: z.string(), shellIds: z.array(z.string().regex(new RegExp("^term_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$"))) });
export type ShellFolder = z.infer<typeof ShellFolder>;

export const ShellListArgs = z.object({ shown: z.number().int().min(0).max(200).refine(checks.listStep, checks.listStep.message).default(100) });
export type ShellListArgs = z.infer<typeof ShellListArgs>;

export const ShellListFields = z.object({ shellCount: z.number().int().min(0).max(9007199254740991) });
export type ShellListFields = z.infer<typeof ShellListFields>;

export const ShellName = z.string().trim().min(1).max(80).refine(checks.shellName, checks.shellName.message);
export type ShellName = z.infer<typeof ShellName>;

export const ShellPageFields = z.object({});
export type ShellPageFields = z.infer<typeof ShellPageFields>;

export const ShellPrompt = z.object({ brackets: z.boolean().optional(), token: z.string().min(1).max(128) });
export type ShellPrompt = z.infer<typeof ShellPrompt>;

export const ShellReport = z.object({ at: z.number().int().min(0).max(9007199254740991), command: z.string().max(2048).nullable(), token: z.string().min(1).max(128) });
export type ShellReport = z.infer<typeof ShellReport>;

export const Signal = z.enum(["SIGINT", "SIGTERM", "SIGHUP", "SIGKILL"]);
export type Signal = z.infer<typeof Signal>;

export const SkillResponse = z.object({ description: z.string(), folder: z.string(), name: z.string(), text: z.string() });
export type SkillResponse = z.infer<typeof SkillResponse>;

export const SocketConnections = z.object({ most: z.number().int().min(1).max(9007199254740991), openFiles: z.number().int().min(0).max(9007199254740991).nullable(), serves: z.number().int().min(1).max(9007199254740991) });
export type SocketConnections = z.infer<typeof SocketConnections>;

export const SpendingAmount = z.object({ cachedInputTokens: z.number().int().min(0).max(9007199254740991), inputTokens: z.number().int().min(0).max(9007199254740991), outputTokens: z.number().int().min(0).max(9007199254740991), usdMicros: z.number().int().min(0).max(9007199254740991) });
export type SpendingAmount = z.infer<typeof SpendingAmount>;

export const StartPhase = z.enum(["installing", "launching"]);
export type StartPhase = z.infer<typeof StartPhase>;

export const StartTaskRequest = z.object({ cwd: z.string().min(1).optional(), effort: z.string().optional(), harness: z.string(), idempotencyKey: z.string().min(1).max(200), launcher: z.string().optional(), launcherDigest: z.string().regex(new RegExp("^[0-9a-f]{64}$")).optional(), model: z.string().optional(), preset: z.string().optional(), startedFrom: z.string().min(1).optional(), worktree: z.boolean().optional(), worktreeFrom: z.string().regex(new RegExp("^(?:task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}|[A-Za-z]{1,4}-[1-9][0-9]{0,8})$")).optional(), worktreeOf: z.string().regex(new RegExp("^(?:task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}|[A-Za-z]{1,4}-[1-9][0-9]{0,8})$")).optional() });
export type StartTaskRequest = z.infer<typeof StartTaskRequest>;

export const StartedInside = z.enum(["agent", "shell"]);
export type StartedInside = z.infer<typeof StartedInside>;

export const StopResponse = z.object({});
export type StopResponse = z.infer<typeof StopResponse>;

export const StoreHealth = z.object({ unreadable: z.string() });
export type StoreHealth = z.infer<typeof StoreHealth>;

export const StreamErrorCode = z.enum(["unavailable", "refused"]);
export type StreamErrorCode = z.infer<typeof StreamErrorCode>;

export const SwitchApproverRequest = z.object({ on: z.boolean() });
export type SwitchApproverRequest = z.infer<typeof SwitchApproverRequest>;

export const SwitchApproverResponse = z.object({});
export type SwitchApproverResponse = z.infer<typeof SwitchApproverResponse>;

export const SwitchLookRequest = z.object({ on: z.boolean() });
export type SwitchLookRequest = z.infer<typeof SwitchLookRequest>;

export const SwitchLookResponse = z.object({});
export type SwitchLookResponse = z.infer<typeof SwitchLookResponse>;

export const TaskArgs = z.object({ id: z.string().regex(new RegExp("^task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$|^[A-Za-z]{1,4}-[1-9][0-9]{0,8}$")) });
export type TaskArgs = z.infer<typeof TaskArgs>;

export const TaskAssignmentRow = z.object({ agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), id: z.string().regex(new RegExp("^asgn_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), preset: z.string().nullable(), shortId: z.string().regex(new RegExp("^[A-Z]{1,4}-[1-9][0-9]{0,8}$")).nullable(), taskId: z.string().regex(new RegExp("^task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), title: z.string() });
export type TaskAssignmentRow = z.infer<typeof TaskAssignmentRow>;

export const TaskBrief = z.string().min(1).max(20000);
export type TaskBrief = z.infer<typeof TaskBrief>;

export const TaskCondition = z.enum(["done"]);
export type TaskCondition = z.infer<typeof TaskCondition>;

export const TaskHolder = z.object({ agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), preset: z.string().nullable() });
export type TaskHolder = z.infer<typeof TaskHolder>;

export const TaskHolderRow = z.object({ agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), id: z.string().regex(new RegExp("^asgn_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), preset: z.string().nullable() });
export type TaskHolderRow = z.infer<typeof TaskHolderRow>;

export const TaskLinkRow = z.object({ address: z.string(), id: z.string().regex(new RegExp("^link_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), labels: z.array(z.object({ text: z.string(), tone: z.enum(["neutral", "accent", "positive", "caution", "attention", "danger"]) })), name: z.string().nullable(), notReadSince: z.string().regex(new RegExp("^(?:(?:\\d\\d[2468][048]|\\d\\d[13579][26]|\\d\\d0[48]|[02468][048]00|[13579][26]00)-02-29|\\d{4}-(?:(?:0[13578]|1[02])-(?:0[1-9]|[12]\\d|3[01])|(?:0[469]|11)-(?:0[1-9]|[12]\\d|30)|(?:02)-(?:0[1-9]|1\\d|2[0-8])))T(?:(?:[01]\\d|2[0-3]):[0-5]\\d:[0-5]\\d(?:\\.\\d+)?(?:Z))$")).nullable() });
export type TaskLinkRow = z.infer<typeof TaskLinkRow>;

export const TaskNoteRow = z.object({ agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable(), at: z.string().regex(new RegExp("^(?:(?:\\d\\d[2468][048]|\\d\\d[13579][26]|\\d\\d0[48]|[02468][048]00|[13579][26]00)-02-29|\\d{4}-(?:(?:0[13578]|1[02])-(?:0[1-9]|[12]\\d|3[01])|(?:0[469]|11)-(?:0[1-9]|[12]\\d|30)|(?:02)-(?:0[1-9]|1\\d|2[0-8])))T(?:(?:[01]\\d|2[0-3]):[0-5]\\d:[0-5]\\d(?:\\.\\d+)?(?:Z))$")), id: z.string(), preset: z.string().nullable(), text: z.string(), textCut: z.boolean() });
export type TaskNoteRow = z.infer<typeof TaskNoteRow>;

export const TaskNoteText = z.string().trim().min(1).refine(checks.taskNoteBytes, checks.taskNoteBytes.message).refine(checks.noteText, checks.noteText.message);
export type TaskNoteText = z.infer<typeof TaskNoteText>;

export const TaskOutcome = z.enum(["done", "cancelled"]);
export type TaskOutcome = z.infer<typeof TaskOutcome>;

export const TaskPageFields = z.object({ holderCount: z.number().int().min(0).max(9007199254740991), linkCount: z.number().int().min(0).max(9007199254740991), noteCount: z.number().int().min(0).max(9007199254740991), openBelowCount: z.number().int().min(0).max(9007199254740991), pastCount: z.number().int().min(0).max(9007199254740991), subtaskCount: z.number().int().min(0).max(9007199254740991), subtaskDoneCount: z.number().int().min(0).max(9007199254740991), waitsOnCount: z.number().int().min(0).max(9007199254740991) });
export type TaskPageFields = z.infer<typeof TaskPageFields>;

export const TaskPastRow = z.object({ agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), endReason: z.enum(["unassigned", "completed", "task_finished", "agent_closed", "parent_ended"]).nullable(), id: z.string().regex(new RegExp("^asgn_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), preset: z.string().nullable() });
export type TaskPastRow = z.infer<typeof TaskPastRow>;

export const TaskStands = z.enum(["held", "available", "put_off"]);
export type TaskStands = z.infer<typeof TaskStands>;

export const TaskState = z.enum(["open", "done", "cancelled"]);
export type TaskState = z.infer<typeof TaskState>;

export const TaskTitle = z.string().trim().min(1).max(200);
export type TaskTitle = z.infer<typeof TaskTitle>;

export const TasksArgs = z.object({});
export type TasksArgs = z.infer<typeof TasksArgs>;

export const TasksFields = z.object({ availableCount: z.number().int().min(0).max(9007199254740991), finishedCount: z.number().int().min(0).max(9007199254740991), heldCount: z.number().int().min(0).max(9007199254740991), putOffCount: z.number().int().min(0).max(9007199254740991) });
export type TasksFields = z.infer<typeof TasksFields>;

export const TerminalClosedReason = z.enum(["user", "exited", "agent_closed", "restarted"]);
export type TerminalClosedReason = z.infer<typeof TerminalClosedReason>;

export const TerminalFailedReason = z.enum(["open_rejected", "daemon_restart"]);
export type TerminalFailedReason = z.infer<typeof TerminalFailedReason>;

export const TerminalKey = z.object({ chord: z.string().max(64), text: z.string().max(256).nullable() });
export type TerminalKey = z.infer<typeof TerminalKey>;

export const TerminalScreen = z.object({ history: z.number().int().min(0).max(9007199254740991), text: z.string().refine(checks.wellFormed, checks.wellFormed.message).refine(checks.screenText, checks.screenText.message) });
export type TerminalScreen = z.infer<typeof TerminalScreen>;

export const TerminalState = z.enum(["creating", "running", "exited", "unknown", "lost", "closing", "closed", "failed"]);
export type TerminalState = z.infer<typeof TerminalState>;

export const Theme = z.enum(["system", "light", "dark"]);
export type Theme = z.infer<typeof Theme>;

export const ThemeArgs = z.object({});
export type ThemeArgs = z.infer<typeof ThemeArgs>;

export const ThemeLists = z.object({});
export type ThemeLists = z.infer<typeof ThemeLists>;

export const ThemeResponse = z.object({ kept: z.array(z.string().regex(new RegExp("^term_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$"))), older: z.array(z.string().regex(new RegExp("^term_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$"))).optional() });
export type ThemeResponse = z.infer<typeof ThemeResponse>;

export const Timestamp = z.string().regex(new RegExp("^(?:(?:\\d\\d[2468][048]|\\d\\d[13579][26]|\\d\\d0[48]|[02468][048]00|[13579][26]00)-02-29|\\d{4}-(?:(?:0[13578]|1[02])-(?:0[1-9]|[12]\\d|3[01])|(?:0[469]|11)-(?:0[1-9]|[12]\\d|30)|(?:02)-(?:0[1-9]|1\\d|2[0-8])))T(?:(?:[01]\\d|2[0-3]):[0-5]\\d:[0-5]\\d(?:\\.\\d+)?(?:Z))$"));
export type Timestamp = z.infer<typeof Timestamp>;

export const TodaysText = z.enum(["same", "different", "unknown", "gone", "noFolder"]);
export type TodaysText = z.infer<typeof TodaysText>;

export const ToldOf = z.enum(["whole", "shared", "preset", "folder", "minimal", "own", "worktree"]);
export type ToldOf = z.infer<typeof ToldOf>;

export const Tone = z.enum(["neutral", "accent", "positive", "caution", "attention", "danger"]);
export type Tone = z.infer<typeof Tone>;

export const ToolCalls = z.enum(["marked", "unmarked", "unread"]);
export type ToolCalls = z.infer<typeof ToolCalls>;

export const TryApproverResponse = z.object({ exitCode: z.number().int().min(-2147483648).max(2147483647).nullable(), problem: z.string().nullable(), stderr: z.string(), stdout: z.string() });
export type TryApproverResponse = z.infer<typeof TryApproverResponse>;

export const TuiTheme = z.enum(["light", "dark"]);
export type TuiTheme = z.infer<typeof TuiTheme>;

export const TurnedAway = z.enum(["name_taken", "no_name"]);
export type TurnedAway = z.infer<typeof TurnedAway>;

export const UnansweredShell = z.object({ shell: z.string(), why: z.string() });
export type UnansweredShell = z.infer<typeof UnansweredShell>;

export const UnaskedVerb = z.object({ readOnly: z.boolean(), verb: z.string() });
export type UnaskedVerb = z.infer<typeof UnaskedVerb>;

export const UndeliverableReason = z.enum(["agent_closed", "gave_up"]);
export type UndeliverableReason = z.infer<typeof UndeliverableReason>;

export const Update = z.object({ closed: z.boolean(), command: z.string().nullable(), date: z.string(), news: z.array(z.string().max(200)).max(5), page: z.string(), version: z.string() });
export type Update = z.infer<typeof Update>;

export const UpdateFailure = z.object({ to: z.string().nullable(), wentBack: z.boolean(), why: z.string().nullable() });
export type UpdateFailure = z.infer<typeof UpdateFailure>;

export const UpdateGoing = z.object({ to: z.string().nullable() });
export type UpdateGoing = z.infer<typeof UpdateGoing>;

export const UpdatesArgs = z.object({});
export type UpdatesArgs = z.infer<typeof UpdatesArgs>;

export const UpdatesLists = z.object({});
export type UpdatesLists = z.infer<typeof UpdatesLists>;

export const ViewFields = z.preprocess(checks.refusingOwnProto, z.record(z.string().regex(new RegExp("^(?!(?:__proto__)$)")), z.unknown()));
export type ViewFields = z.infer<typeof ViewFields>;

export const ViewKey = z.string().regex(new RegExp("^(?!(?:__proto__)$)"));
export type ViewKey = z.infer<typeof ViewKey>;

export const ViewName = z.string().regex(new RegExp("^[a-z][a-z_]*(\\.[a-z][a-z_]*)?$"));
export type ViewName = z.infer<typeof ViewName>;

export const ViewRow = z.preprocess(checks.refusingOwnProto, z.record(z.string().regex(new RegExp("^(?!(?:__proto__)$)")), z.unknown()));
export type ViewRow = z.infer<typeof ViewRow>;

export const WaitVerdict = z.enum(["met", "never", "bounced", "pending"]);
export type WaitVerdict = z.infer<typeof WaitVerdict>;

export const WorktreesRoot = z.object({ branch: z.string(), folder: z.string() });
export type WorktreesRoot = z.infer<typeof WorktreesRoot>;

export const Activity = z.object({ confidence: z.number().min(0).max(1), detail: z.string().max(200).optional(), observedAt: Timestamp, resetsAt: Timestamp.optional(), source: ActivitySource, value: ActivityValue });
export type Activity = z.infer<typeof Activity>;

export const AddTaskNoteRequest = z.object({ idempotencyKey: IdempotencyKey, text: TaskNoteText });
export type AddTaskNoteRequest = z.infer<typeof AddTaskNoteRequest>;

export const AgentCommandResponse = z.object({ agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), eventIds: z.array(EventId) });
export type AgentCommandResponse = z.infer<typeof AgentCommandResponse>;

export const AgentListHeadline = z.object({ at: Timestamp, text: z.string() });
export type AgentListHeadline = z.infer<typeof AgentListHeadline>;

export const AgentNameRow = z.object({ id: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), label: z.string(), state: AgentState });
export type AgentNameRow = z.infer<typeof AgentNameRow>;

export const AgentsSettings = z.object({ loginShell: z.string().nullable(), shell: AgentShell });
export type AgentsSettings = z.infer<typeof AgentsSettings>;

export const AnswerAttentionRequest = z.object({ decision: ApprovalDecision, idempotencyKey: IdempotencyKey, reason: DenialReason.optional() }).refine(checks.reasonOnDenial, checks.reasonOnDenial.message);
export type AnswerAttentionRequest = z.infer<typeof AnswerAttentionRequest>;

export const AnswerAttentionResponse = z.object({ eventIds: z.array(EventId), reasonGiven: z.boolean().optional() });
export type AnswerAttentionResponse = z.infer<typeof AnswerAttentionResponse>;

export const AnswerPageRequest = z.object({ address: z.string().min(1).max(12288), agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), answers: z.array(PageAnswer).min(1).max(30), idempotencyKey: z.string().min(1).max(200), open: z.array(z.string()).max(30).optional() });
export type AnswerPageRequest = z.infer<typeof AnswerPageRequest>;

export const ApprovalDetail = z.object({ command: z.string().nullable(), cut: z.array(ApprovalDetailField), cwd: z.string().nullable(), files: ApprovalFiles.nullable().default(null), input: z.array(ApprovalInput).default([]), path: z.string().nullable(), says: z.string().nullable().default(null), titled: z.boolean().default(false), tool: z.string() });
export type ApprovalDetail = z.infer<typeof ApprovalDetail>;

export const AskedPageRow = z.object({ address: z.string(), answeredCount: z.number().int().min(0).max(9007199254740991), decisionCount: z.number().int().min(0).max(9007199254740991), decisions: z.array(AskedDecisionRow).max(4), id: z.string().regex(new RegExp("^attn_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")) });
export type AskedPageRow = z.infer<typeof AskedPageRow>;

export const AskedQuestion = z.object({ many: z.boolean(), options: z.array(AnswerOption), picksOnly: z.boolean().optional(), question: z.string().nullable() });
export type AskedQuestion = z.infer<typeof AskedQuestion>;

export const AskedShell = z.object({ failed: z.string().optional(), inside: StartedInside.optional(), shell: z.string() });
export type AskedShell = z.infer<typeof AskedShell>;

export const Assignment = z.object({ agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), endReason: AssignmentEndReason.nullable(), id: z.string().regex(new RegExp("^asgn_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), preset: Preset.nullable(), state: AssignmentState, taskId: z.string().regex(new RegExp("^task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")) });
export type Assignment = z.infer<typeof Assignment>;

export const AssignmentsFields = z.object({ assignmentCount: z.number().int().min(0).max(9007199254740991), last: TaskAssignmentRow.optional(), openTasks: z.number().int().min(0).max(9007199254740991) });
export type AssignmentsFields = z.infer<typeof AssignmentsFields>;

export const AssignmentsLists = z.object({ assignments: z.array(TaskAssignmentRow).max(200) });
export type AssignmentsLists = z.infer<typeof AssignmentsLists>;

export const AwayMail = z.object({ connected: z.boolean(), held: AwayHeld.optional(), id: z.string().regex(new RegExp("^msg_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), on: ComputerName, refused: AwayRefused.optional(), state: AwayState, to: z.string() });
export type AwayMail = z.infer<typeof AwayMail>;

export const AwayMessage = z.object({ id: z.string().regex(new RegExp("^msg_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), on: ComputerName, refused: AwayRefused.optional(), sentAt: Timestamp, state: AwayState, text: z.string(), to: z.string() });
export type AwayMessage = z.infer<typeof AwayMessage>;

export const AwaySender = z.object({ agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), computer: z.string().regex(new RegExp("^host_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), name: AgentName.optional(), on: ComputerName });
export type AwaySender = z.infer<typeof AwaySender>;

export const BackgroundCount = z.object({ jobs: z.number().int().min(0).max(4294967295), kind: BackgroundKind.nullable(), nextJobAt: Timestamp.nullable(), running: z.number().int().min(0).max(4294967295) });
export type BackgroundCount = z.infer<typeof BackgroundCount>;

export const BackgroundItem = z.object({ command: z.string().nullable(), id: z.string(), kind: BackgroundKind, nextAt: Timestamp.nullable(), repeats: z.boolean(), title: z.string().nullable() });
export type BackgroundItem = z.infer<typeof BackgroundItem>;

export const ChangedFile = z.object({ added: z.number().int().min(0).max(9007199254740991).optional(), change: FileChange, from: z.string().optional(), path: z.string(), removed: z.number().int().min(0).max(9007199254740991).optional(), text: z.string().optional() });
export type ChangedFile = z.infer<typeof ChangedFile>;

export const ChooseColoursRequest = z.object({ colours: Colours, idempotencyKey: IdempotencyKey });
export type ChooseColoursRequest = z.infer<typeof ChooseColoursRequest>;

export const ChooseThemeRequest = z.object({ idempotencyKey: IdempotencyKey, theme: Theme });
export type ChooseThemeRequest = z.infer<typeof ChooseThemeRequest>;

export const CloseAgentRequest = z.object({ confirmBusy: z.boolean().optional(), confirmedBusy: z.array(BusyShell).optional(), force: z.boolean().optional(), generation: z.number().int().min(0).max(9007199254740991), idempotencyKey: IdempotencyKey, keepShells: z.array(z.string().regex(new RegExp("^term_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$"))).optional() });
export type CloseAgentRequest = z.infer<typeof CloseAgentRequest>;

export const CloseShellRequest = z.object({ confirmBusy: z.boolean().optional(), confirmedProgram: z.string().max(200).optional(), force: z.boolean().optional(), generation: z.number().int().min(0).max(9007199254740991), idempotencyKey: IdempotencyKey });
export type CloseShellRequest = z.infer<typeof CloseShellRequest>;

export const Codex = z.object({ cli: z.string().nullable(), commandSocket: CommandSocket.nullable().optional(), daemon: z.string().nullable(), serverDown: ServerDown.nullable().optional(), toolCalls: ToolCalls.nullable().optional() });
export type Codex = z.infer<typeof Codex>;

export const ComputerAgent = z.object({ id: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), name: AgentName.optional() });
export type ComputerAgent = z.infer<typeof ComputerAgent>;

export const ComputerRow = z.object({ called: ComputerName.nullable(), held: AwayHeld.nullable(), host: z.string().nullable(), id: z.string().regex(new RegExp("^host_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), name: z.string().nullable(), said: z.string().nullable(), since: Timestamp.nullable(), ssh: z.string().nullable(), state: ComputerState, waiting: z.number().int().min(0).max(4294967295) });
export type ComputerRow = z.infer<typeof ComputerRow>;

export const ComputersFields = z.object({ calledThere: ComputerName.nullable(), host: z.string(), mayAct: z.boolean(), name: z.string().nullable() });
export type ComputersFields = z.infer<typeof ComputersFields>;

export const ConfigLists = z.object({ mistakes: z.array(ConfigMistake).max(20), waiting: z.array(ConfigWaiting).max(20) });
export type ConfigLists = z.infer<typeof ConfigLists>;

export const Containment = z.discriminatedUnion("state", [z.object({ oomPolicy: z.boolean(), state: z.literal("scoped"), swap: MemoryCap, systemd: z.number().int().min(1).max(9007199254740991), terminal: MemoryCap, total: MemoryCap }), z.object({ state: z.literal("uncontained"), why: z.string() }), z.object({ state: z.literal("unchecked") })]);
export type Containment = z.infer<typeof Containment>;

export const CreateTaskResponse = z.object({ agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).optional(), assignmentId: z.string().regex(new RegExp("^asgn_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable(), effort: Effort.optional(), eventIds: z.array(EventId), model: ModelName.optional(), notice: z.string().optional(), project: z.string().optional(), shortId: z.string().regex(new RegExp("^[A-Z]{1,4}-[1-9][0-9]{0,8}$")).optional(), taskId: z.string().regex(new RegExp("^task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")) });
export type CreateTaskResponse = z.infer<typeof CreateTaskResponse>;

export const DefaultAgentNameRequest = z.object({ cwd: z.string().min(1), project: NameOrNone.optional() });
export type DefaultAgentNameRequest = z.infer<typeof DefaultAgentNameRequest>;

export const Device = z.object({ expiresAt: Timestamp.nullable(), id: z.string().regex(new RegExp("^dev_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), kind: DeviceKind, lastSeenAt: Timestamp, name: z.string(), origin: z.string().nullable(), pairedAt: Timestamp });
export type Device = z.infer<typeof Device>;

export const DismissAttentionRequest = z.object({ idempotencyKey: IdempotencyKey });
export type DismissAttentionRequest = z.infer<typeof DismissAttentionRequest>;

export const DismissAttentionResponse = z.object({ eventIds: z.array(EventId) });
export type DismissAttentionResponse = z.infer<typeof DismissAttentionResponse>;

export const DismissNoticeRequest = z.object({ idempotencyKey: IdempotencyKey });
export type DismissNoticeRequest = z.infer<typeof DismissNoticeRequest>;

export const DismissNoticeResponse = z.object({ eventIds: z.array(EventId) });
export type DismissNoticeResponse = z.infer<typeof DismissNoticeResponse>;

export const Environment = z.object({ host: z.string().default(""), id: z.string().regex(new RegExp("^env_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), kind: EnvironmentKind });
export type Environment = z.infer<typeof Environment>;

export const ErrorResponse = z.object({ busy: z.array(BusyShell).optional(), closing: z.string().optional(), error: ErrorCode, fields: z.array(FieldRefused).optional(), message: z.string() });
export type ErrorResponse = z.infer<typeof ErrorResponse>;

export const EscalateRequest = z.object({ idempotencyKey: IdempotencyKey, options: z.array(z.string()).optional(), page: z.string().refine(checks.wellFormed, checks.wellFormed.message).optional(), summary: z.string().trim().min(1) });
export type EscalateRequest = z.infer<typeof EscalateRequest>;

export const EventEnvelope = z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.string(), id: EventId, payload: z.unknown(), ts: z.string(), type: z.string() });
export type EventEnvelope = z.infer<typeof EventEnvelope>;

export const ExternalRef = z.object({ environmentId: z.string().regex(new RegExp("^env_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), id: z.string().min(1), kind: ExternalRefKind });
export type ExternalRef = z.infer<typeof ExternalRef>;

export const FinishTaskRequest = z.object({ cascade: z.boolean().optional(), idempotencyKey: IdempotencyKey, note: FinishNoteText.optional(), outcome: TaskOutcome });
export type FinishTaskRequest = z.infer<typeof FinishTaskRequest>;

export const FinishedTaskRow = z.object({ finishedAt: z.string().regex(new RegExp("^(?:(?:\\d\\d[2468][048]|\\d\\d[13579][26]|\\d\\d0[48]|[02468][048]00|[13579][26]00)-02-29|\\d{4}-(?:(?:0[13578]|1[02])-(?:0[1-9]|[12]\\d|3[01])|(?:0[469]|11)-(?:0[1-9]|[12]\\d|30)|(?:02)-(?:0[1-9]|1\\d|2[0-8])))T(?:(?:[01]\\d|2[0-3]):[0-5]\\d:[0-5]\\d(?:\\.\\d+)?(?:Z))$")).nullable(), id: z.string().regex(new RegExp("^task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), linkCount: z.number().int().min(0).max(9007199254740991), links: z.array(LinkChip).max(5), outcome: z.enum(["done", "cancelled"]), parentShortId: z.string().regex(new RegExp("^[A-Z]{1,4}-[1-9][0-9]{0,8}$")).optional(), parentTaskId: z.string().regex(new RegExp("^task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).optional(), project: z.string().nullable(), shortId: z.string().regex(new RegExp("^[A-Z]{1,4}-[1-9][0-9]{0,8}$")).nullable(), title: z.string() });
export type FinishedTaskRow = z.infer<typeof FinishedTaskRow>;

export const Fits = z.object({ copy: z.string().optional(), database: DatabaseFit, holder: z.array(z.string()), version: z.string() });
export type Fits = z.infer<typeof Fits>;

export const FolderFile = z.object({ address: z.string(), bytes: z.number().int().min(0).max(9007199254740991), kept: z.boolean(), modifiedAt: Timestamp, path: z.string() });
export type FolderFile = z.infer<typeof FolderFile>;

export const Foreground = z.object({ command: z.string(), since: Timestamp });
export type Foreground = z.infer<typeof Foreground>;

export const HarnessDefaults = z.object({ effort: Effort.optional(), harness: HarnessId, model: ModelName.optional(), models: z.array(ModelName) });
export type HarnessDefaults = z.infer<typeof HarnessDefaults>;

export const HarnessModel = z.object({ description: z.string().nullable(), efforts: z.array(Effort).optional(), id: ModelName, name: z.string() });
export type HarnessModel = z.infer<typeof HarnessModel>;

export const HarnessVerbs = z.object({ harness: HarnessId, opening: z.string().nullable(), verbs: z.array(UnaskedVerb) });
export type HarnessVerbs = z.infer<typeof HarnessVerbs>;

export const Headline = z.object({ at: Timestamp, taskId: z.string().regex(new RegExp("^task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), text: z.string() });
export type Headline = z.infer<typeof Headline>;

export const HeldTaskRow = z.object({ heldSince: z.string().regex(new RegExp("^(?:(?:\\d\\d[2468][048]|\\d\\d[13579][26]|\\d\\d0[48]|[02468][048]00|[13579][26]00)-02-29|\\d{4}-(?:(?:0[13578]|1[02])-(?:0[1-9]|[12]\\d|3[01])|(?:0[469]|11)-(?:0[1-9]|[12]\\d|30)|(?:02)-(?:0[1-9]|1\\d|2[0-8])))T(?:(?:[01]\\d|2[0-3]):[0-5]\\d:[0-5]\\d(?:\\.\\d+)?(?:Z))$")), holderCount: z.number().int().min(0).max(9007199254740991), holders: z.array(TaskHolder).max(3), id: z.string().regex(new RegExp("^task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), linkCount: z.number().int().min(0).max(9007199254740991), links: z.array(LinkChip).max(5), parentShortId: z.string().regex(new RegExp("^[A-Z]{1,4}-[1-9][0-9]{0,8}$")).nullable(), parentTaskId: z.string().regex(new RegExp("^task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).optional(), project: z.string().nullable(), shortId: z.string().regex(new RegExp("^[A-Z]{1,4}-[1-9][0-9]{0,8}$")).nullable(), title: z.string() });
export type HeldTaskRow = z.infer<typeof HeldTaskRow>;

export const HolderError = z.object({ code: z.string().refine(checks.wellFormed, checks.wellFormed.message), message: z.string().refine(checks.wellFormed, checks.wellFormed.message), protocol: HolderVersions.optional(), request: z.string().refine(checks.wellFormed, checks.wellFormed.message) });
export type HolderError = z.infer<typeof HolderError>;

export const HolderExitStatus = z.discriminatedUnion("type", [z.object({ code: HolderExitCode, type: z.literal("exited") }), z.object({ signal: z.string().refine(checks.wellFormed, checks.wellFormed.message), type: z.literal("signalled") }), z.object({ type: z.literal("unknown") })]);
export type HolderExitStatus = z.infer<typeof HolderExitStatus>;

export const HolderHelloFrozen = z.object({ protocol: HolderVersions });
export type HolderHelloFrozen = z.infer<typeof HolderHelloFrozen>;

export const HolderHelloReplyFrozen = z.object({ protocol: HolderVersions, version: HolderProtocolVersion });
export type HolderHelloReplyFrozen = z.infer<typeof HolderHelloReplyFrozen>;

export const HolderHelloRequest = z.object({ protocol: HolderVersions, writer: z.boolean().optional() });
export type HolderHelloRequest = z.infer<typeof HolderHelloRequest>;

export const HolderProcessSpec = z.object({ argv: HolderArgv, cwd: z.string().min(1).refine(checks.wellFormed, checks.wellFormed.message), env: HolderEnv, generation: z.number().int().min(0).max(9007199254740991), palette: HolderPalette.optional(), theme: HolderTheme.optional() });
export type HolderProcessSpec = z.infer<typeof HolderProcessSpec>;

export const HolderSetTagsRequest = z.object({ tags: HolderTags });
export type HolderSetTagsRequest = z.infer<typeof HolderSetTagsRequest>;

export const HolderSetThemeRequest = z.object({ palette: HolderPalette.optional(), theme: HolderTheme.nullable() });
export type HolderSetThemeRequest = z.infer<typeof HolderSetThemeRequest>;

export const HolderSignalRequest = z.object({ generation: z.number().int().min(0).max(9007199254740991).optional(), signal: HolderSignal });
export type HolderSignalRequest = z.infer<typeof HolderSignalRequest>;

export const HolderSpawnSpec = z.object({ argv: HolderArgv, containment: HolderContainment.optional(), cwd: z.string().min(1).refine(checks.wellFormed, checks.wellFormed.message), env: HolderEnv, generation: z.number().int().min(0).max(9007199254740991), historyLines: z.number().int().min(0).max(100000).default(10000), palette: HolderPalette.optional(), protocol: HolderVersions, size: HolderSize, socket: z.string().min(1).refine(checks.wellFormed, checks.wellFormed.message), tags: HolderTags, terminalId: HolderTerminalId, theme: HolderTheme.optional() });
export type HolderSpawnSpec = z.infer<typeof HolderSpawnSpec>;

export const HolderSubscribeRequest = z.object({ from: HolderSubscribeFrom.optional() });
export type HolderSubscribeRequest = z.infer<typeof HolderSubscribeRequest>;

export const HookAck = z.object({ agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), offered: z.array(OfferToken) });
export type HookAck = z.infer<typeof HookAck>;

export const HookReply = z.object({ exitCode: z.number().int().min(0).max(255), offered: z.array(OfferToken), stderr: z.string(), stdout: z.string() });
export type HookReply = z.infer<typeof HookReply>;

export const HookRequest = z.object({ agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), event: HookEvent, payload: z.unknown(), pid: z.number().int().min(-9007199254740991).max(9007199254740991), ppid: z.number().int().min(-9007199254740991).max(9007199254740991), protocolVersion: ProtocolVersion });
export type HookRequest = z.infer<typeof HookRequest>;

export const Installed = z.object({ by: InstalledBy.optional(), folder: z.string(), problem: z.string().optional() });
export type Installed = z.infer<typeof Installed>;

export const KeysLists = z.object({ app: z.array(KeyBindingRow).max(200), problems: z.array(KeyProblemRow).max(20), terminal: z.array(KeyTextRow).max(200) });
export type KeysLists = z.infer<typeof KeysLists>;

export const KeysResponse = z.object({ app: z.array(AppKey), problems: z.array(KeysProblem), terminal: z.array(TerminalKey) });
export type KeysResponse = z.infer<typeof KeysResponse>;

export const Launch = z.object({ cwd: z.string().min(1).optional(), effort: Effort.optional(), harness: HarnessId, launcher: LauncherName.optional(), launcherDigest: z.string().regex(new RegExp("^[0-9a-f]{64}$")).optional(), model: ModelName.optional(), preset: Preset.optional(), startedFrom: z.string().min(1).optional(), worktree: z.boolean().optional(), worktreeFrom: z.string().regex(new RegExp("^(?:task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}|[A-Za-z]{1,4}-[1-9][0-9]{0,8})$")).optional(), worktreeOf: z.string().regex(new RegExp("^(?:task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}|[A-Za-z]{1,4}-[1-9][0-9]{0,8})$")).optional() });
export type Launch = z.infer<typeof Launch>;

export const LaunchAgentRequest = z.object({ cols: z.number().int().min(2).max(1000).optional(), compactWindowTokens: CompactWindowTokens.optional(), cwd: z.string().min(1), effort: Effort.optional(), harness: HarnessId, idempotencyKey: IdempotencyKey, instructions: LaunchInstructions.optional(), launcher: LauncherName.optional(), launcherDigest: z.string().regex(new RegExp("^[0-9a-f]{64}$")).optional(), model: ModelName.optional(), name: AgentName.optional(), permissionMode: PermissionMode.optional(), project: NameOrNone.optional(), remote: RemoteStart.optional(), rows: z.number().int().min(2).max(1000).optional(), session: PastSessionId.optional() }).refine(checks.permissionModeFitsHarness, checks.permissionModeFitsHarness.message);
export type LaunchAgentRequest = z.infer<typeof LaunchAgentRequest>;

export const LaunchAgentResponse = z.object({ agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), effort: Effort.optional(), effortUnchecked: z.boolean().optional(), eventIds: z.array(EventId), model: ModelName.optional(), terminalId: z.string().regex(new RegExp("^term_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable() });
export type LaunchAgentResponse = z.infer<typeof LaunchAgentResponse>;

export const LauncherConnection = z.object({ forSeconds: z.number().int().min(0).max(9007199254740991).optional(), state: ConnectState, why: z.string().optional() });
export type LauncherConnection = z.infer<typeof LauncherConnection>;

export const LinkLabel = z.object({ text: z.string(), tone: Tone });
export type LinkLabel = z.infer<typeof LinkLabel>;

export const ListedLauncher = z.object({ command: z.array(z.string()), connect: z.array(z.string()).optional(), digest: z.string().regex(new RegExp("^[0-9a-f]{64}$")).nullable(), effort: Effort.optional(), harness: HarnessId.nullable(), model: ModelName.optional(), models: z.array(ModelName), name: LauncherName, problem: z.string().nullable(), remote: z.boolean().default(false), started: LauncherStarted });
export type ListedLauncher = z.infer<typeof ListedLauncher>;

export const MadePageRun = z.object({ at: z.string().regex(new RegExp("^(?:(?:\\d\\d[2468][048]|\\d\\d[13579][26]|\\d\\d0[48]|[02468][048]00|[13579][26]00)-02-29|\\d{4}-(?:(?:0[13578]|1[02])-(?:0[1-9]|[12]\\d|3[01])|(?:0[469]|11)-(?:0[1-9]|[12]\\d|30)|(?:02)-(?:0[1-9]|1\\d|2[0-8])))T(?:(?:[01]\\d|2[0-3]):[0-5]\\d:[0-5]\\d(?:\\.\\d+)?(?:Z))$")).nullable(), how: MadePageRunEnd, why: z.string().nullable() });
export type MadePageRun = z.infer<typeof MadePageRun>;

export const Message = z.object({ agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), id: z.string().regex(new RegExp("^msg_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), state: MailboxState });
export type Message = z.infer<typeof Message>;

export const MessageSender = z.discriminatedUnion("kind", [z.object({ kind: z.literal("human") }), z.object({ agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), kind: z.literal("agent") }), z.object({ kind: z.literal("bazhen") }), z.object({ agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), computer: z.string().regex(new RegExp("^host_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), kind: z.literal("away"), name: AgentName.optional(), on: ComputerName }), z.object({ kind: z.literal("unknown") })]);
export type MessageSender = z.infer<typeof MessageSender>;

export const NameComputerRequest = z.object({ name: OwnComputerName.nullable() });
export type NameComputerRequest = z.infer<typeof NameComputerRequest>;

export const NeedsYouFields = z.object({ approverBy: ApproverBy.optional(), approverFile: z.string().optional(), approverHarness: HarnessId.optional(), approverOn: z.boolean().default(false), approverProblem: z.string().optional(), closedCount: z.number().int().min(0).max(9007199254740991), filesFolder: z.string().optional(), openCount: z.number().int().min(0).max(9007199254740991), openings: z.array(z.number().int().min(0).max(9007199254740991)), unansweredAt: z.array(Timestamp) });
export type NeedsYouFields = z.infer<typeof NeedsYouFields>;

export const NoneFound = z.object({ unanswered: UnansweredShell.optional() });
export type NoneFound = z.infer<typeof NoneFound>;

export const NotebookFolder = z.object({ below: z.string(), files: z.array(z.object({ address: z.string(), bytes: z.number().int().min(0).max(9007199254740991), kept: z.boolean(), modifiedAt: z.string().regex(new RegExp("^(?:(?:\\d\\d[2468][048]|\\d\\d[13579][26]|\\d\\d0[48]|[02468][048]00|[13579][26]00)-02-29|\\d{4}-(?:(?:0[13578]|1[02])-(?:0[1-9]|[12]\\d|3[01])|(?:0[469]|11)-(?:0[1-9]|[12]\\d|30)|(?:02)-(?:0[1-9]|1\\d|2[0-8])))T(?:(?:[01]\\d|2[0-3]):[0-5]\\d:[0-5]\\d(?:\\.\\d+)?(?:Z))$")), path: z.string() })), more: z.boolean(), path: z.string(), project: z.string().nullable(), task: FolderTask.nullable() });
export type NotebookFolder = z.infer<typeof NotebookFolder>;

export const NotebookRow = z.object({ address: z.string(), file: NotebookRowFile.nullable(), kind: NotebookRowKind, name: z.string(), project: z.string().nullable(), task: FolderTask.nullable() });
export type NotebookRow = z.infer<typeof NotebookRow>;

export const Notice = z.object({ actions: z.array(z.string()), closeReason: z.string().nullable(), closedBy: z.string().nullable(), closedFrom: ClosedFrom.nullable(), id: z.string().regex(new RegExp("^ntc_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), kind: z.string(), openedAt: Timestamp, state: NoticeState, summary: z.string() });
export type Notice = z.infer<typeof Notice>;

export const ObservedMessage = z.object({ accepted: z.boolean(), at: Timestamp, from: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), id: z.string().regex(new RegExp("^obs_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), summary: z.string(), to: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")) });
export type ObservedMessage = z.infer<typeof ObservedMessage>;

export const ObservedRow = z.object({ accepted: z.boolean(), at: Timestamp, direction: ObservedDirection, id: z.string().regex(new RegExp("^obs_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), otherId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), otherLabel: z.string(), summary: z.string() });
export type ObservedRow = z.infer<typeof ObservedRow>;

export const OpenShellRequest = z.object({ cols: z.number().int().min(2).max(1000).optional(), cwd: z.string().min(1).optional(), idempotencyKey: IdempotencyKey, linkedAgentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).optional(), rows: z.number().int().min(2).max(1000).optional() }).refine(checks.linkedShellTakesNoCwd, checks.linkedShellTakesNoCwd.message);
export type OpenShellRequest = z.infer<typeof OpenShellRequest>;

export const OpenedFile = z.object({ address: z.string(), openedAt: z.string().regex(new RegExp("^(?:(?:\\d\\d[2468][048]|\\d\\d[13579][26]|\\d\\d0[48]|[02468][048]00|[13579][26]00)-02-29|\\d{4}-(?:(?:0[13578]|1[02])-(?:0[1-9]|[12]\\d|3[01])|(?:0[469]|11)-(?:0[1-9]|[12]\\d|30)|(?:02)-(?:0[1-9]|1\\d|2[0-8])))T(?:(?:[01]\\d|2[0-3]):[0-5]\\d:[0-5]\\d(?:\\.\\d+)?(?:Z))$")), path: z.string(), project: z.string().nullable(), says: z.string().nullable(), task: FolderTask.nullable() });
export type OpenedFile = z.infer<typeof OpenedFile>;

export const PageDecision = z.object({ number: z.number().int().min(1).max(4294967295), options: z.array(PageOption), question: z.string(), shown: z.string().regex(new RegExp("^[0-9a-f]{64}$")) });
export type PageDecision = z.infer<typeof PageDecision>;

export const PageLookRequest = z.object({ idempotencyKey: IdempotencyKey, look: TuiTheme });
export type PageLookRequest = z.infer<typeof PageLookRequest>;

export const PairingCodeResponse = z.object({ code: z.string().min(10).max(10), expiresAt: Timestamp, origins: z.array(z.string()) });
export type PairingCodeResponse = z.infer<typeof PairingCodeResponse>;

export const PastSession = z.object({ heldBy: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable(), id: PastSessionId, title: z.string().nullable(), updatedAt: Timestamp });
export type PastSession = z.infer<typeof PastSession>;

export const PinAgentRequest = z.object({ idempotencyKey: IdempotencyKey, pinned: z.boolean() });
export type PinAgentRequest = z.infer<typeof PinAgentRequest>;

export const PluginChangeRow = z.object({ at: Timestamp, deviceId: z.string().regex(new RegExp("^dev_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), deviceName: z.string(), devicePairedAt: Timestamp, folder: z.string(), id: z.string(), name: z.string(), stopped: z.boolean() });
export type PluginChangeRow = z.infer<typeof PluginChangeRow>;

export const PluginConfirmation = z.object({ at: Timestamp, deviceId: z.string().regex(new RegExp("^dev_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), deviceName: z.string(), devicePairedAt: Timestamp });
export type PluginConfirmation = z.infer<typeof PluginConfirmation>;

export const PluginContents = z.object({ files: z.array(PluginFile), folder: z.string(), leadsTo: z.string().nullable(), pages: z.array(z.string()), parts: z.array(PluginPart) });
export type PluginContents = z.infer<typeof PluginContents>;

export const PluginRun = z.object({ at: Timestamp, problem: z.string().nullable() });
export type PluginRun = z.infer<typeof PluginRun>;

export const PrefixView = z.object({ fields: PrefixFields, lists: PrefixLists });
export type PrefixView = z.infer<typeof PrefixView>;

export const PresetDefinition = z.object({ color: z.string().nullable().default(null), description: z.string(), icon: z.string().nullable().default(null), key: Preset, notesFolder: z.string().nullable().default(null), priority: z.number().int().min(-9007199254740991).max(9007199254740991).default(0), prompt: z.string(), source: PresetSource, title: z.string() });
export type PresetDefinition = z.infer<typeof PresetDefinition>;

export const ProjectsLists = z.object({ projects: z.array(ProjectRow).max(500) });
export type ProjectsLists = z.infer<typeof ProjectsLists>;

export const QuestionAnswer = z.object({ picks: z.array(z.string()).optional(), words: MessageBody.optional() });
export type QuestionAnswer = z.infer<typeof QuestionAnswer>;

export const RecentFolder = z.object({ folder: z.string(), id: z.string(), usedAt: Timestamp });
export type RecentFolder = z.infer<typeof RecentFolder>;

export const RelaunchAgentRequest = z.object({ fresh: z.boolean().optional(), generation: z.number().int().min(0).max(9007199254740991), idempotencyKey: IdempotencyKey, launcherDigest: z.string().regex(new RegExp("^[0-9a-f]{64}$")).optional() });
export type RelaunchAgentRequest = z.infer<typeof RelaunchAgentRequest>;

export const Reminders = z.object({ nearlyFull: ReminderText, shortened: ReminderText });
export type Reminders = z.infer<typeof Reminders>;

export const RemoteLine = z.object({ greeting: RemoteGreeting.optional(), pass: PassResponse.optional(), refused: RemoteRefusal.optional(), v: z.number().int().min(0).max(4294967295) });
export type RemoteLine = z.infer<typeof RemoteLine>;

export const RemoteSession = z.object({ folder: z.string(), heldBy: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable(), id: z.string().regex(new RegExp("^[0-9A-Za-z_]{1,128}$")), title: z.string(), updatedAt: Timestamp, working: z.boolean() });
export type RemoteSession = z.infer<typeof RemoteSession>;

export const RenameAgentRequest = z.object({ idempotencyKey: IdempotencyKey, name: AgentName });
export type RenameAgentRequest = z.infer<typeof RenameAgentRequest>;

export const RenameShellRequest = z.object({ idempotencyKey: IdempotencyKey, name: ShellName.nullable() });
export type RenameShellRequest = z.infer<typeof RenameShellRequest>;

export const ReopenNeedRequest = z.object({ idempotencyKey: IdempotencyKey });
export type ReopenNeedRequest = z.infer<typeof ReopenNeedRequest>;

export const ReopenNeedResponse = z.object({ eventIds: z.array(EventId) });
export type ReopenNeedResponse = z.infer<typeof ReopenNeedResponse>;

export const ReplyAttentionResponse = z.object({ eventIds: z.array(EventId), messageId: z.string().regex(new RegExp("^msg_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable() });
export type ReplyAttentionResponse = z.infer<typeof ReplyAttentionResponse>;

export const ResendAttentionRequest = z.object({ idempotencyKey: IdempotencyKey });
export type ResendAttentionRequest = z.infer<typeof ResendAttentionRequest>;

export const ResendAttentionResponse = z.object({ eventIds: z.array(EventId), messageId: z.string().regex(new RegExp("^msg_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")) });
export type ResendAttentionResponse = z.infer<typeof ResendAttentionResponse>;

export const RespawnAgentRequest = z.object({ generation: z.number().int().min(0).max(9007199254740991), idempotencyKey: IdempotencyKey, launcherDigest: z.string().regex(new RegExp("^[0-9a-f]{64}$")).optional() });
export type RespawnAgentRequest = z.infer<typeof RespawnAgentRequest>;

export const RestartAgentRequest = z.object({ confirmBusy: z.boolean().optional(), generation: z.number().int().min(0).max(9007199254740991), idempotencyKey: IdempotencyKey, launcherDigest: z.string().regex(new RegExp("^[0-9a-f]{64}$")).optional() });
export type RestartAgentRequest = z.infer<typeof RestartAgentRequest>;

export const RestartShellRequest = z.object({ generation: z.number().int().min(0).max(9007199254740991), idempotencyKey: IdempotencyKey, retype: z.literal(true).optional() });
export type RestartShellRequest = z.infer<typeof RestartShellRequest>;

export const RunningHolder = z.object({ build: z.string().nullable(), contained: z.boolean().nullable().optional(), holderPid: z.number().int().min(1).max(9007199254740991).nullable().optional(), protocol: z.array(z.string()), socket: z.string().optional(), stats: DaemonHolderStats.nullable().optional(), terminalId: z.string() });
export type RunningHolder = z.infer<typeof RunningHolder>;

export const RuntimeHealthReport = z.object({ kind: z.string(), state: RuntimeReportState, version: z.string().nullable() });
export type RuntimeHealthReport = z.infer<typeof RuntimeHealthReport>;

export const SearchHit = z.object({ file: SearchFile.nullable(), line: z.string(), under: z.string().nullable() });
export type SearchHit = z.infer<typeof SearchHit>;

export const SearchTask = z.object({ id: z.string().regex(new RegExp("^task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), shortId: z.string().regex(new RegExp("^[A-Z]{1,4}-[1-9][0-9]{0,8}$")).nullable(), stands: SearchStands, title: z.string() });
export type SearchTask = z.infer<typeof SearchTask>;

export const SendMessageRequest = z.object({ body: MessageBody, idempotencyKey: IdempotencyKey, on: ComputerName.optional() });
export type SendMessageRequest = z.infer<typeof SendMessageRequest>;

export const SendMessageResponse = z.object({ eventIds: z.array(EventId), messageId: z.string().regex(new RegExp("^msg_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")) });
export type SendMessageResponse = z.infer<typeof SendMessageResponse>;

export const ShellCommandResponse = z.object({ eventIds: z.array(EventId), terminalId: z.string().regex(new RegExp("^term_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")) });
export type ShellCommandResponse = z.infer<typeof ShellCommandResponse>;

export const ShellFailure = z.object({ reason: TerminalFailedReason });
export type ShellFailure = z.infer<typeof ShellFailure>;

export const ShellListRow = z.object({ busy: z.boolean(), creatingSince: Timestamp.nullable(), currentCwd: z.string().nullable(), cwd: z.string(), environmentId: z.string().regex(new RegExp("^env_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), generation: z.number().int().min(0).max(9007199254740991), givenUp: z.boolean(), id: z.string().regex(new RegExp("^term_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), label: z.string(), linkedAgentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable(), name: z.string().nullable(), needsRestart: z.boolean(), openedAt: Timestamp.nullable(), retypeable: z.boolean(), started: z.boolean().nullable(), state: TerminalState });
export type ShellListRow = z.infer<typeof ShellListRow>;

export const SignalAgentRequest = z.object({ generation: z.number().int().min(0).max(9007199254740991), idempotencyKey: IdempotencyKey, signal: Signal });
export type SignalAgentRequest = z.infer<typeof SignalAgentRequest>;

export const SkillsRefused = z.object({ harness: HarnessId, launcher: LauncherName.nullable(), why: z.string() });
export type SkillsRefused = z.infer<typeof SkillsRefused>;

export const SpendingAgent = z.object({ harness: z.enum(["claude-code", "codex", "opencode"]), id: z.string(), name: z.string().nullable(), project: z.string().nullable(), spent: SpendingAmount.nullable(), state: z.enum(["starting", "running", "exited", "unknown", "lost", "closing", "closed", "failed"]).nullable() });
export type SpendingAgent = z.infer<typeof SpendingAgent>;

export const SpendingDay = z.object({ day: z.string(), spent: SpendingAmount });
export type SpendingDay = z.infer<typeof SpendingDay>;

export const SpendingProject = z.object({ agents: z.number().int().min(0).max(4294967295), project: z.string().nullable(), spent: SpendingAmount, spentNothing: z.number().int().min(0).max(4294967295), unknown: z.number().int().min(0).max(4294967295) });
export type SpendingProject = z.infer<typeof SpendingProject>;

export const StartDetail = z.object({ doing: z.string(), phase: StartPhase });
export type StartDetail = z.infer<typeof StartDetail>;

export const StreamClientFrame = z.discriminatedUnion("type", [z.object({ cols: z.number().int().min(2).max(1000), mode: AttachmentMode, protocolId: z.string().optional(), resumes: Resumes.optional(), rows: z.number().int().min(2).max(1000), type: z.literal("hello") }), z.object({ cols: z.number().int().min(2).max(1000), rows: z.number().int().min(2).max(1000), type: z.literal("resize") }), z.object({ type: z.literal("engage") }), z.object({ epoch: z.number().int().min(0).max(9007199254740991), type: z.literal("epoch") }), z.object({ shown: z.boolean(), type: z.literal("shown") }), z.object({ type: z.literal("ping") })]);
export type StreamClientFrame = z.infer<typeof StreamClientFrame>;

export const StreamServerFrame = z.discriminatedUnion("type", [z.object({ attachmentId: z.string().regex(new RegExp("^att_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), resumeToken: z.string().optional(), type: z.literal("attached") }), z.object({ driven: z.boolean().optional(), driver: z.boolean(), driverDevice: z.string().optional(), epoch: z.number().int().min(0).max(9007199254740991), type: z.literal("lease") }), z.object({ type: z.literal("pong") }), z.object({ historyLines: z.number().int().min(0).max(9007199254740991).optional(), type: z.literal("snapshot_start") }), z.object({ type: z.literal("snapshot_end") }), z.object({ cols: z.number().int().min(1).max(1000), rows: z.number().int().min(1).max(1000), type: z.literal("geometry") }), z.object({ type: z.literal("input_dropped") }), z.object({ exit: ExitStatus, generation: z.number().int().min(0).max(9007199254740991), type: z.literal("exited") }), z.object({ type: z.literal("closed") }), z.object({ reason: EndedReason, type: z.literal("ended") }), z.object({ code: StreamErrorCode, message: z.string(), type: z.literal("error") }), z.object({ message: z.string(), type: z.literal("notice") })]);
export type StreamServerFrame = z.infer<typeof StreamServerFrame>;

export const SubtaskRow = z.object({ id: z.string().regex(new RegExp("^task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), shortId: z.string().regex(new RegExp("^[A-Z]{1,4}-[1-9][0-9]{0,8}$")).nullable(), stands: TaskStands.nullable(), state: z.enum(["open", "done", "cancelled"]), title: z.string() });
export type SubtaskRow = z.infer<typeof SubtaskRow>;

export const Task = z.object({ createdBy: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable(), id: z.string().regex(new RegExp("^task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), parentTaskId: z.string().regex(new RegExp("^task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable(), shortId: z.string().regex(new RegExp("^[A-Z]{1,4}-[1-9][0-9]{0,8}$")).optional(), state: TaskState, title: z.string() });
export type Task = z.infer<typeof Task>;

export const TaskCard = z.object({ brief: z.string(), briefCut: z.boolean(), createdAt: z.string().regex(new RegExp("^(?:(?:\\d\\d[2468][048]|\\d\\d[13579][26]|\\d\\d0[48]|[02468][048]00|[13579][26]00)-02-29|\\d{4}-(?:(?:0[13578]|1[02])-(?:0[1-9]|[12]\\d|3[01])|(?:0[469]|11)-(?:0[1-9]|[12]\\d|30)|(?:02)-(?:0[1-9]|1\\d|2[0-8])))T(?:(?:[01]\\d|2[0-3]):[0-5]\\d:[0-5]\\d(?:\\.\\d+)?(?:Z))$")), createdBy: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable(), finishedAt: z.string().regex(new RegExp("^(?:(?:\\d\\d[2468][048]|\\d\\d[13579][26]|\\d\\d0[48]|[02468][048]00|[13579][26]00)-02-29|\\d{4}-(?:(?:0[13578]|1[02])-(?:0[1-9]|[12]\\d|3[01])|(?:0[469]|11)-(?:0[1-9]|[12]\\d|30)|(?:02)-(?:0[1-9]|1\\d|2[0-8])))T(?:(?:[01]\\d|2[0-3]):[0-5]\\d:[0-5]\\d(?:\\.\\d+)?(?:Z))$")).nullable(), finishedBy: z.object({ agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable() }).nullable(), id: z.string().regex(new RegExp("^task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), lastAgentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable(), note: z.string().nullable(), noteCut: z.boolean(), parentShortId: z.string().regex(new RegExp("^[A-Z]{1,4}-[1-9][0-9]{0,8}$")).nullable(), parentTaskId: z.string().regex(new RegExp("^task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable(), parentTitle: z.string().nullable(), project: z.string().nullable(), shortId: z.string().regex(new RegExp("^[A-Z]{1,4}-[1-9][0-9]{0,8}$")).nullable(), stands: TaskStands.nullable(), state: z.enum(["open", "done", "cancelled"]), title: z.string() });
export type TaskCard = z.infer<typeof TaskCard>;

export const TaskCommandResponse = z.object({ eventIds: z.array(EventId), openBelowCount: z.number().int().min(0).max(9007199254740991).optional() });
export type TaskCommandResponse = z.infer<typeof TaskCommandResponse>;

export const TaskNote = z.object({ agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable(), at: Timestamp, eventId: EventId, preset: Preset.nullable(), taskId: z.string().regex(new RegExp("^task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), text: z.string() });
export type TaskNote = z.infer<typeof TaskNote>;

export const TaskWait = z.object({ id: z.string().regex(new RegExp("^task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), shortId: z.string().regex(new RegExp("^[A-Z]{1,4}-[1-9][0-9]{0,8}$")).nullable(), stands: TaskStands, title: z.string() });
export type TaskWait = z.infer<typeof TaskWait>;

export const Terminals = z.object({ host: HostPtys.nullable(), max: z.number().int().min(1).max(9007199254740991), open: z.number().int().min(0).max(9007199254740991), refusing: Refusing.nullable() });
export type Terminals = z.infer<typeof Terminals>;

export const TextPiece = z.discriminatedUnion("kind", [z.object({ kind: z.literal("words"), text: z.string() }), z.object({ kind: z.literal("filled"), with: FilledIn })]);
export type TextPiece = z.infer<typeof TextPiece>;

export const ThemeFields = z.object({ colours: Colours, look: TuiTheme, theme: Theme });
export type ThemeFields = z.infer<typeof ThemeFields>;

export const ThisBazhen = z.object({ by: InstalledBy.optional(), checkout: z.boolean(), folder: z.string(), version: z.string() });
export type ThisBazhen = z.infer<typeof ThisBazhen>;

export const ToldPart = z.object({ of: ToldOf, text: z.string() });
export type ToldPart = z.infer<typeof ToldPart>;

export const TurnedAwayRow = z.object({ at: Timestamp, host: z.string(), id: z.string().regex(new RegExp("^host_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), name: z.string().nullable(), why: TurnedAway });
export type TurnedAwayRow = z.infer<typeof TurnedAwayRow>;

export const UnlinkShellRequest = z.object({ generation: z.number().int().min(0).max(9007199254740991), idempotencyKey: IdempotencyKey });
export type UnlinkShellRequest = z.infer<typeof UnlinkShellRequest>;

export const Updates = z.object({ failed: z.string().optional(), lookedAt: z.string().optional(), looking: Looking, newer: NewerVersion.optional() });
export type Updates = z.infer<typeof Updates>;

export const UsageLimit = z.object({ resetsAt: Timestamp.optional(), usedPercent: z.number().min(0), window: z.string().min(1).max(60) });
export type UsageLimit = z.infer<typeof UsageLimit>;

export const ViewClientFrame = z.discriminatedUnion("type", [z.object({ args: ViewFields.default({}), gen: z.number().int().min(0).max(4294967295), sub: z.number().int().min(0).max(4294967295), type: z.literal("open"), view: ViewName }), z.object({ sub: z.number().int().min(0).max(4294967295), type: z.literal("close") }), z.object({ type: z.literal("visibility"), visible: z.boolean() }), z.object({ type: z.literal("ping") })]);
export type ViewClientFrame = z.infer<typeof ViewClientFrame>;

export const ViewLists = z.preprocess(checks.refusingOwnProto, z.record(z.string().regex(new RegExp("^(?!(?:__proto__)$)")), z.array(ViewRow)));
export type ViewLists = z.infer<typeof ViewLists>;

export const ViewOp = z.discriminatedUnion("op", [z.object({ field: ViewKey, op: z.literal("set"), value: z.unknown() }), z.object({ field: ViewKey, op: z.literal("unset") }), z.object({ list: ViewKey, op: z.literal("list") }), z.object({ list: ViewKey, op: z.literal("unlist") }), z.object({ id: z.string(), list: ViewKey, op: z.literal("drop") }), z.object({ list: ViewKey, op: z.literal("put"), row: ViewRow }), z.object({ ids: z.array(z.string()), list: ViewKey, op: z.literal("order") })]);
export type ViewOp = z.infer<typeof ViewOp>;

export const WaitCondition = z.discriminatedUnion("on", [z.object({ agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), on: z.literal("agent"), until: AgentCondition }), z.object({ on: z.literal("shell"), shellId: z.string().regex(new RegExp("^term_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), until: ShellCondition }), z.object({ on: z.literal("task"), taskId: z.string().regex(new RegExp("^(?:task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}|[A-Za-z]{1,4}-[1-9][0-9]{0,8})$")), until: TaskCondition }), z.object({ messageId: z.string().regex(new RegExp("^msg_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), on: z.literal("reply") })]);
export type WaitCondition = z.infer<typeof WaitCondition>;

export const WaitMessagesRequest = z.object({ messageIds: z.array(z.string().regex(new RegExp("^msg_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$"))).min(1).max(100), timeoutMs: z.number().int().min(0).max(600000), until: MessageCondition.optional() });
export type WaitMessagesRequest = z.infer<typeof WaitMessagesRequest>;

export const Web = z.object({ app: z.string().nullable().optional(), appRefused: z.string().optional(), externalOrigins: z.array(z.string()), from: OriginsFrom.nullable() });
export type Web = z.infer<typeof Web>;

export const WorktreesResponse = z.object({ others: z.number().int().min(0).max(9007199254740991), worktrees: z.array(ListedWorktree) });
export type WorktreesResponse = z.infer<typeof WorktreesResponse>;

export const AgentCard = z.object({ attachCommand: z.string().nullable(), canOpenShell: z.boolean(), commands: z.array(AgentCommand), compactWindowTokens: z.number().int().min(0).max(4294967295).nullable(), cwd: z.string(), effort: Effort.nullable().default(null), environmentId: z.string().regex(new RegExp("^env_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), exit: ExitStatus.nullable(), externalRef: ExternalRef.nullable(), generation: z.number().int().min(0).max(9007199254740991).nullable(), harness: HarnessId, headline: Headline.nullable(), id: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), labels: Labels, lastStartedAt: Timestamp.nullable(), launchedBy: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable(), launchedByLabel: z.string().nullable(), launcher: LauncherName.nullable(), model: ModelName.nullable(), name: z.string(), needsRestart: NeedsRestart.nullable(), permissionMode: PermissionMode.nullable(), project: z.string(), promptChanged: z.boolean(), remote: RemoteWork.nullable().default(null), resumable: z.boolean(), startRequestedAt: Timestamp.nullable(), starting: StartDetail.nullable(), state: AgentState, terminalId: z.string().regex(new RegExp("^term_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable(), terminalState: TerminalState.nullable(), theme: TuiTheme, themes: z.array(TuiTheme) });
export type AgentCard = z.infer<typeof AgentCard>;

export const AgentListRow = z.object({ activity: ActivityValue.nullable(), background: BackgroundCount.nullable(), contextUsedPercent: z.number().nullable(), harness: HarnessId, headline: AgentListHeadline.nullable(), id: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), label: z.string(), labels: Labels, model: z.string().nullable(), name: z.string(), needsYou: z.boolean(), pinned: z.boolean(), project: z.string(), remote: z.boolean(), shells: ShellCount, startOverdueAt: Timestamp.nullable(), startPhase: StartPhase.nullable(), state: AgentState, stateChangedAt: Timestamp });
export type AgentListRow = z.infer<typeof AgentListRow>;

export const AgentMessage = z.object({ answers: z.string().regex(new RegExp("^attn_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).optional(), id: z.string().regex(new RegExp("^msg_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), sender: MessageSender, sentAt: Timestamp, settledAt: Timestamp.nullable(), state: MailboxState, text: z.string(), to: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")) });
export type AgentMessage = z.infer<typeof AgentMessage>;

export const AgentNamesLists = z.object({ agents: z.array(AgentNameRow) });
export type AgentNamesLists = z.infer<typeof AgentNamesLists>;

export const AgentToldResponse = z.discriminatedUnion("kind", [z.object({ kind: z.literal("told"), minimal: z.boolean(), parts: z.array(ToldPart), today: TodaysText }), z.object({ kind: z.literal("nothing"), worktree: z.string().optional() }), z.object({ kind: z.literal("unkept") })]);
export type AgentToldResponse = z.infer<typeof AgentToldResponse>;

export const AskedPagesLists = z.object({ pages: z.array(AskedPageRow).max(100) });
export type AskedPagesLists = z.infer<typeof AskedPagesLists>;

export const AssignmentsView = z.object({ fields: AssignmentsFields, lists: AssignmentsLists });
export type AssignmentsView = z.infer<typeof AssignmentsView>;

export const Attention = z.object({ actions: z.array(AttentionAction), agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), closeReason: AttentionCloseReason.nullable(), detail: ApprovalDetail.nullable().default(null), id: z.string().regex(new RegExp("^attn_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), kind: AttentionKind, messageId: z.string().regex(new RegExp("^msg_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable(), openedAt: Timestamp, state: AttentionState, summary: z.string(), taskId: z.string().nullable() });
export type Attention = z.infer<typeof Attention>;

export const AvailableTaskRow = z.object({ createdAt: z.string().regex(new RegExp("^(?:(?:\\d\\d[2468][048]|\\d\\d[13579][26]|\\d\\d0[48]|[02468][048]00|[13579][26]00)-02-29|\\d{4}-(?:(?:0[13578]|1[02])-(?:0[1-9]|[12]\\d|3[01])|(?:0[469]|11)-(?:0[1-9]|[12]\\d|30)|(?:02)-(?:0[1-9]|1\\d|2[0-8])))T(?:(?:[01]\\d|2[0-3]):[0-5]\\d:[0-5]\\d(?:\\.\\d+)?(?:Z))$")), createdBy: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable(), id: z.string().regex(new RegExp("^task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), linkCount: z.number().int().min(0).max(9007199254740991), links: z.array(LinkChip).max(5), parentShortId: z.string().regex(new RegExp("^[A-Z]{1,4}-[1-9][0-9]{0,8}$")).optional(), parentTaskId: z.string().regex(new RegExp("^task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).optional(), project: z.string().nullable(), shortId: z.string().regex(new RegExp("^[A-Z]{1,4}-[1-9][0-9]{0,8}$")).nullable(), title: z.string(), waitsOn: z.array(TaskWait).max(3), waitsOnCount: z.number().int().min(0).max(9007199254740991) });
export type AvailableTaskRow = z.infer<typeof AvailableTaskRow>;

export const Background = z.object({ asOf: Timestamp.nullable(), items: z.array(BackgroundItem), live: z.boolean() });
export type Background = z.infer<typeof Background>;

export const CapturedEnv = z.object({ asked: AskedShell.optional(), capturedAt: z.string(), kept: z.number().int().min(0).max(9007199254740991), removed: z.record(z.string(), z.number().int().min(0).max(9007199254740991)), source: EnvSource });
export type CapturedEnv = z.infer<typeof CapturedEnv>;

export const Computer = z.object({ agents: z.array(ComputerAgent).optional(), connected: z.boolean(), name: ComputerName });
export type Computer = z.infer<typeof Computer>;

export const ComputersLists = z.object({ computers: z.array(ComputerRow), turnedAway: z.array(TurnedAwayRow).max(16) });
export type ComputersLists = z.infer<typeof ComputersLists>;

export const ConfigView = z.object({ fields: ConfigFields, lists: ConfigLists });
export type ConfigView = z.infer<typeof ConfigView>;

export const CreateTaskRequest = z.object({ brief: NewTaskBrief, cwd: z.string().regex(new RegExp("^\\/.*")).optional(), idempotencyKey: IdempotencyKey, launch: Launch.optional(), parentTaskId: z.string().regex(new RegExp("^(?:task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}|[A-Za-z]{1,4}-[1-9][0-9]{0,8})$")).optional(), project: z.string().min(1).refine(checks.wellFormed, checks.wellFormed.message).optional(), title: NewTaskTitle });
export type CreateTaskRequest = z.infer<typeof CreateTaskRequest>;

export const DevicesResponse = z.object({ devices: z.array(Device), thisDevice: z.string().regex(new RegExp("^dev_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable() });
export type DevicesResponse = z.infer<typeof DevicesResponse>;

export const EventEnvelopeFrame = z.discriminatedUnion("type", [z.object({ event: EventEnvelope, type: z.literal("event") }), z.object({ reason: ResetReason, type: z.literal("reset") })]);
export type EventEnvelopeFrame = z.infer<typeof EventEnvelopeFrame>;

export const FolderFiles = z.object({ files: z.array(FolderFile), more: z.boolean(), pinned: z.array(z.string()).optional() });
export type FolderFiles = z.infer<typeof FolderFiles>;

export const HarnessModelsResponse = z.object({ models: z.array(HarnessModel) });
export type HarnessModelsResponse = z.infer<typeof HarnessModelsResponse>;

export const HealthResponse = z.object({ appVersion: z.string(), build: z.string().optional(), computerName: z.string().min(1).max(64).optional(), daemonId: z.string().regex(new RegExp("^host_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).optional(), page: z.string().optional(), protocolId: z.string(), runtimes: z.array(RuntimeHealthReport), status: HealthStatus, store: StoreHealth.optional(), v: z.number().int().min(0).max(4294967295).optional() });
export type HealthResponse = z.infer<typeof HealthResponse>;

export const Holder = z.object({ binary: z.string().nullable(), build: z.string().nullable(), holders: z.array(RunningHolder), reason: z.string().nullable() });
export type Holder = z.infer<typeof Holder>;

export const HolderExited = z.object({ generation: z.number().int().min(0).max(9007199254740991), status: HolderExitStatus });
export type HolderExited = z.infer<typeof HolderExited>;

export const HolderHelloReply = z.object({ alternate: z.boolean(), childPid: z.number().int().min(1).max(9007199254740991), childStart: z.number().int().min(0).max(9007199254740991), engine: z.boolean().optional(), exit: HolderExitStatus.nullable(), generation: z.number().int().min(0).max(9007199254740991), historyLines: z.number().int().min(0).max(9007199254740991), holderPid: z.number().int().min(1).max(9007199254740991), holderStart: z.number().int().min(0).max(9007199254740991), offset: z.number().int().min(0).max(9007199254740991), protocol: HolderVersions, size: HolderSize, sized: z.boolean().optional(), tags: HolderTags, terminalId: HolderTerminalId, title: z.string().refine(checks.wellFormed, checks.wellFormed.message), version: HolderProtocolVersion, writer: z.boolean() });
export type HolderHelloReply = z.infer<typeof HolderHelloReply>;

export const KeysView = z.object({ fields: KeysFields, lists: KeysLists });
export type KeysView = z.infer<typeof KeysView>;

export const LaunchersResponse = z.object({ harnesses: z.array(HarnessDefaults).default([]), launchers: z.array(ListedLauncher), noneFound: NoneFound.optional(), problem: z.string().nullable() });
export type LaunchersResponse = z.infer<typeof LaunchersResponse>;

export const Link = z.object({ address: z.string(), id: z.string().regex(new RegExp("^link_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), labels: z.array(LinkLabel), name: z.string().nullable(), notReadSince: Timestamp.optional() });
export type Link = z.infer<typeof Link>;

export const MadePage = z.object({ lastRun: MadePageRun.nullable(), madeAt: z.string().regex(new RegExp("^(?:(?:\\d\\d[2468][048]|\\d\\d[13579][26]|\\d\\d0[48]|[02468][048]00|[13579][26]00)-02-29|\\d{4}-(?:(?:0[13578]|1[02])-(?:0[1-9]|[12]\\d|3[01])|(?:0[469]|11)-(?:0[1-9]|[12]\\d|30)|(?:02)-(?:0[1-9]|1\\d|2[0-8])))T(?:(?:[01]\\d|2[0-3]):[0-5]\\d:[0-5]\\d(?:\\.\\d+)?(?:Z))$")).nullable(), making: z.boolean(), plugin: z.string().nullable() });
export type MadePage = z.infer<typeof MadePage>;

export const NeedRow = z.object({ actions: z.array(AttentionAction), agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable(), agentLabel: z.string().nullable(), agentPlace: AgentPlace.nullable(), agentShortLabel: z.string().nullable(), answersInTerminal: z.boolean(), asks: z.array(AskedQuestion).optional(), closeText: z.string().nullable(), closedAt: Timestamp.nullable(), detail: ApprovalDetail.nullable(), id: z.string(), kind: z.string(), label: z.string(), openedAt: Timestamp, openedEvent: z.number().int().min(0).max(9007199254740991), project: z.string().nullable(), refusesAt: Timestamp.nullable(), reopenable: z.boolean(), source: NeedSource, summary: z.string(), summaryCut: z.boolean(), tone: Tone, unanswered: z.boolean() });
export type NeedRow = z.infer<typeof NeedRow>;

export const Notebook = z.object({ folders: z.array(NotebookFolder), more: z.boolean() });
export type Notebook = z.infer<typeof Notebook>;

export const NotebookFile = z.object({ address: z.string(), folder: NotebookFolder });
export type NotebookFile = z.infer<typeof NotebookFile>;

export const NotebookLevel = z.object({ cut: z.boolean(), hidden: z.boolean(), next: z.string().nullable(), project: z.string().nullable(), rest: z.number().int().min(0).max(4294967295), rows: z.array(NotebookRow), task: FolderTask.nullable() });
export type NotebookLevel = z.infer<typeof NotebookLevel>;

export const NotebookOpened = z.object({ files: z.array(OpenedFile) });
export type NotebookOpened = z.infer<typeof NotebookOpened>;

export const PageDecisions = z.object({ address: z.string(), asked: z.array(PageQuestion).optional(), decisions: z.array(PageDecision), mistakes: z.array(PageMistake) });
export type PageDecisions = z.infer<typeof PageDecisions>;

export const PastSessionsResponse = z.object({ sessions: z.array(PastSession) });
export type PastSessionsResponse = z.infer<typeof PastSessionsResponse>;

export const PluginOffer = z.object({ altered: z.boolean(), confirmed: PluginContents.nullable(), fingerprint: z.string().regex(new RegExp("^[0-9a-f]{64}$")), name: z.string(), now: PluginContents, passedOver: z.array(z.string()).max(8), passedOverMore: z.number().int().min(0).max(4294967295), title: z.string() });
export type PluginOffer = z.infer<typeof PluginOffer>;

export const PluginPartRow = z.object({ behind: z.array(z.string()), lastRun: PluginRun.nullable(), name: z.string(), run: z.string(), timeLimitSeconds: z.number().int().min(0).max(4294967295) });
export type PluginPartRow = z.infer<typeof PluginPartRow>;

export const PresetsResponse = z.object({ files: z.array(z.string()), folder: z.string(), notices: z.array(PresetProblem), presets: z.array(PresetDefinition), problems: z.array(PresetProblem) });
export type PresetsResponse = z.infer<typeof PresetsResponse>;

export const ProjectsView = z.object({ fields: ProjectsFields, lists: ProjectsLists });
export type ProjectsView = z.infer<typeof ProjectsView>;

export const RecentFoldersLists = z.object({ folders: z.array(RecentFolder) });
export type RecentFoldersLists = z.infer<typeof RecentFoldersLists>;

export const RemoteSessionsResponse = z.object({ box: z.string().nullable(), repositories: z.array(z.string()), sessions: z.array(RemoteSession) });
export type RemoteSessionsResponse = z.infer<typeof RemoteSessionsResponse>;

export const ReplyAttentionRequest = z.object({ answers: z.array(QuestionAnswer).optional(), body: MessageBody, idempotencyKey: IdempotencyKey });
export type ReplyAttentionRequest = z.infer<typeof ReplyAttentionRequest>;

export const RepositoryChanges = z.object({ failed: z.string().optional(), files: z.array(ChangedFile), folder: z.string(), name: z.string() });
export type RepositoryChanges = z.infer<typeof RepositoryChanges>;

export const SearchName = z.object({ alike: z.number().int().min(0).max(9007199254740991), at: z.string().regex(new RegExp("^(?:(?:\\d\\d[2468][048]|\\d\\d[13579][26]|\\d\\d0[48]|[02468][048]00|[13579][26]00)-02-29|\\d{4}-(?:(?:0[13578]|1[02])-(?:0[1-9]|[12]\\d|3[01])|(?:0[469]|11)-(?:0[1-9]|[12]\\d|30)|(?:02)-(?:0[1-9]|1\\d|2[0-8])))T(?:(?:[01]\\d|2[0-3]):[0-5]\\d:[0-5]\\d(?:\\.\\d+)?(?:Z))$")).nullable(), below: z.string(), file: SearchFile.nullable(), fileCount: z.number().int().min(0).max(9007199254740991), like: z.string().nullable(), name: z.string(), of: SearchNamed, path: z.string(), project: z.string().nullable(), task: SearchTask.nullable() });
export type SearchName = z.infer<typeof SearchName>;

export const SearchResult = z.object({ at: z.string().regex(new RegExp("^(?:(?:\\d\\d[2468][048]|\\d\\d[13579][26]|\\d\\d0[48]|[02468][048]00|[13579][26]00)-02-29|\\d{4}-(?:(?:0[13578]|1[02])-(?:0[1-9]|[12]\\d|3[01])|(?:0[469]|11)-(?:0[1-9]|[12]\\d|30)|(?:02)-(?:0[1-9]|1\\d|2[0-8])))T(?:(?:[01]\\d|2[0-3]):[0-5]\\d:[0-5]\\d(?:\\.\\d+)?(?:Z))$")).nullable(), below: z.string(), fileCount: z.number().int().min(0).max(9007199254740991), files: z.array(SearchFile).max(20), hit: SearchHit.nullable(), pages: z.number().int().min(0).max(9007199254740991), part: SearchPart, places: z.number().int().min(0).max(9007199254740991), project: z.string().nullable(), task: SearchTask.nullable() });
export type SearchResult = z.infer<typeof SearchResult>;

export const Shell = z.object({ attachCommand: z.string().nullable(), commands: z.array(ShellCommand), creatingSince: Timestamp.optional(), currentCwd: z.string().nullable().default(null), cwd: z.string(), environmentId: z.string().regex(new RegExp("^env_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), failure: ShellFailure.nullable().default(null), foreground: Foreground.nullable().default(null), generation: z.number().int().min(0).max(9007199254740991), givenUp: z.boolean().default(false), givesUpAt: Timestamp.nullable().default(null), id: z.string().regex(new RegExp("^term_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), lastCommand: ShellCommandLine.nullable().default(null), linkedAgentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable(), name: z.string().nullable().default(null), needsRestart: NeedsRestart.nullable().default(null), openedAt: Timestamp.nullable().default(null), retypeable: z.boolean().default(false), started: z.boolean().nullable().default(null), state: TerminalState, theme: TuiTheme });
export type Shell = z.infer<typeof Shell>;

export const ShellListLists = z.object({ folders: z.array(ShellFolder), shells: z.array(ShellListRow) });
export type ShellListLists = z.infer<typeof ShellListLists>;

export const ShellRow = z.object({ attachCommand: z.string().nullable(), busy: z.boolean(), commands: z.array(ShellCommand), creatingSince: Timestamp.optional(), currentCwd: z.string().nullable().default(null), cwd: z.string(), environmentId: z.string().regex(new RegExp("^env_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), failure: ShellFailure.nullable().default(null), foreground: Foreground.nullable().default(null), generation: z.number().int().min(0).max(9007199254740991), givenUp: z.boolean().default(false), givesUpAt: Timestamp.nullable().default(null), id: z.string().regex(new RegExp("^term_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), label: z.string(), lastCommand: ShellCommandLine.nullable().default(null), linkedAgentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable(), linkedAgentLabel: z.string().nullable(), name: z.string().nullable().default(null), needsRestart: NeedsRestart.nullable().default(null), openedAt: Timestamp.nullable().default(null), retypeable: z.boolean().default(false), started: z.boolean().nullable().default(null), state: TerminalState, theme: TuiTheme });
export type ShellRow = z.infer<typeof ShellRow>;

export const SkillsResponse = z.object({ folder: z.string(), problems: z.array(PresetProblem), refused: z.array(SkillsRefused), skills: z.array(ListedSkill) });
export type SkillsResponse = z.infer<typeof SkillsResponse>;

export const Spending = z.object({ agentCount: z.number().int().min(0).max(4294967295), agents: z.array(SpendingAgent), days: z.array(SpendingDay), projects: z.array(SpendingProject), total: SpendingAmount });
export type Spending = z.infer<typeof Spending>;

export const TaskPageLists = z.object({ holders: z.array(TaskHolderRow).max(20), links: z.array(TaskLinkRow).max(50), notes: z.array(TaskNoteRow).max(20), openBelow: z.array(OpenBelowRow).max(20), past: z.array(TaskPastRow).max(20), subtasks: z.array(SubtaskRow).max(100), task: z.array(TaskCard).max(1), waitsOn: z.array(TaskWait).max(3) });
export type TaskPageLists = z.infer<typeof TaskPageLists>;

export const TextPart = z.object({ of: PartOf, pieces: z.array(TextPiece) });
export type TextPart = z.infer<typeof TextPart>;

export const ThemeView = z.object({ fields: ThemeFields, lists: ThemeLists });
export type ThemeView = z.infer<typeof ThemeView>;

export const UpdatesFields = z.object({ failure: UpdateFailure.nullable(), going: UpdateGoing.nullable(), installed: z.string().nullable(), looking: Looking, newer: Update.nullable(), this: ThisBazhen.nullable() });
export type UpdatesFields = z.infer<typeof UpdatesFields>;

export const Usage = z.object({ contextUsedPercent: z.number().min(0).max(100).optional(), contextUsedTokens: z.number().int().min(0).max(9007199254740991).optional(), contextWindowTokens: z.number().int().min(1).max(9007199254740991).optional(), effort: Effort.optional(), limits: z.array(UsageLimit).max(20).optional(), model: z.string().max(200).optional() });
export type Usage = z.infer<typeof Usage>;

export const ViewBody = z.object({ fields: ViewFields, lists: ViewLists }).refine(checks.viewBodyRows, checks.viewBodyRows.message);
export type ViewBody = z.infer<typeof ViewBody>;

export const WaitMessagesResponse = z.object({ away: z.array(AwayMail).optional(), messages: z.array(Message) });
export type WaitMessagesResponse = z.infer<typeof WaitMessagesResponse>;

export const WaitRequest = z.object({ condition: WaitCondition, resumed: z.boolean().optional(), timeoutMs: z.number().int().min(0).max(600000) });
export type WaitRequest = z.infer<typeof WaitRequest>;

export const Agent = z.object({ activity: Activity.optional(), attachCommand: z.string().nullable().default(null), background: BackgroundCount.nullable().default(null), canOpenShell: z.boolean().default(false), commands: z.array(AgentCommand).default([]), compactWindowTokens: z.number().int().min(0).max(4294967295).nullable().default(null), cwd: z.string(), effort: Effort.nullable().default(null), environmentId: z.string().regex(new RegExp("^env_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), exit: ExitStatus.nullable(), externalRef: ExternalRef.nullable(), generation: z.number().int().min(0).max(9007199254740991).nullable(), harness: HarnessId, headline: Headline.nullable().default(null), id: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), labels: Labels.default({}), lastStartedAt: Timestamp.nullable().default(null), launchedBy: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable().default(null), launcher: LauncherName.nullable().default(null), listening: z.boolean().default(false), model: ModelName.nullable().default(null), name: z.string().default(""), needsRestart: NeedsRestart.nullable().default(null), permissionMode: PermissionMode.nullable().default(null), project: z.string(), promptChanged: z.boolean().default(false), remote: RemoteWork.nullable().default(null), resumable: z.boolean().default(false), startRequestedAt: Timestamp.nullable().default(null), starting: StartDetail.nullable().default(null), state: AgentState, terminalId: z.string().regex(new RegExp("^term_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable(), theme: TuiTheme.default("dark"), themes: z.array(TuiTheme).default(["dark"]), usage: Usage.optional() });
export type Agent = z.infer<typeof Agent>;

export const AgentChangesResponse = z.object({ folder: z.string(), inRepository: z.boolean(), repositories: z.array(RepositoryChanges) });
export type AgentChangesResponse = z.infer<typeof AgentChangesResponse>;

export const AgentListLists = z.object({ agents: z.array(AgentListRow), groups: z.array(AgentListGroup) });
export type AgentListLists = z.infer<typeof AgentListLists>;

export const AgentLive = z.object({ activity: Activity.nullable(), background: Background.nullable(), id: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), listening: z.boolean(), usage: Usage.nullable() });
export type AgentLive = z.infer<typeof AgentLive>;

export const AgentNamesView = z.object({ fields: AgentNamesFields, lists: AgentNamesLists });
export type AgentNamesView = z.infer<typeof AgentNamesView>;

export const AskedPagesView = z.object({ fields: AskedPagesFields, lists: AskedPagesLists });
export type AskedPagesView = z.infer<typeof AskedPagesView>;

export const ComputersResponse = z.object({ computers: z.array(Computer) });
export type ComputersResponse = z.infer<typeof ComputersResponse>;

export const ComputersView = z.object({ fields: ComputersFields, lists: ComputersLists });
export type ComputersView = z.infer<typeof ComputersView>;

export const DoctorResponse = z.object({ agentCli: AgentCli.optional(), agents: AgentsSettings, appVersion: z.string(), codex: Codex.optional(), config: ConfigFile, containment: Containment.optional(), env: CapturedEnv, holder: Holder.optional(), hookClient: HookClient, installed: Installed.optional(), launchers: LaunchersResponse.optional(), lingering: z.boolean().optional(), notifications: Notifications.optional(), protocolId: z.string(), runtimes: z.array(RuntimeHealthReport), socket: SocketConnections.optional(), terminals: Terminals.optional(), updates: Updates.optional(), web: Web.optional() });
export type DoctorResponse = z.infer<typeof DoctorResponse>;

export const Event = z.discriminatedUnion("type", [z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("environment"), id: EventId, payload: z.object({ kind: EnvironmentKind }), ts: z.string(), type: z.literal("environment.registered") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("environment"), id: EventId, payload: z.object({ harness: HarnessId, previous: z.string().nullable(), version: z.string().min(1) }), ts: z.string(), type: z.literal("environment.harness_version") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("agent"), id: EventId, payload: z.object({ compactWindowTokens: z.number().int().min(100000).max(10000000).optional(), cwd: z.string(), environmentId: z.string().regex(new RegExp("^env_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), harness: HarnessId, launchedBy: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).optional(), name: z.string().optional(), nameOrdinal: z.number().int().min(1).max(9007199254740991).optional(), project: z.string(), promptHash: z.string().optional(), runtime: z.string().min(1).optional(), terminalId: z.string().regex(new RegExp("^term_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable() }), ts: z.string(), type: z.literal("agent.launched") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("agent"), id: EventId, payload: z.object({ name: z.string(), previous: z.string() }), ts: z.string(), type: z.literal("agent.renamed") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("agent"), id: EventId, payload: z.object({}), ts: z.string(), type: z.literal("agent.pinned") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("agent"), id: EventId, payload: z.object({}), ts: z.string(), type: z.literal("agent.unpinned") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("agent"), id: EventId, payload: z.object({ externalRef: ExternalRef.nullable(), harnessName: z.string().optional(), runtimeRef: RuntimeRefPayload.nullable(), theme: TuiTheme.optional() }), ts: z.string(), type: z.literal("agent.running") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("agent"), id: EventId, payload: z.object({ sign: ReadySign }), ts: z.string(), type: z.literal("agent.ready") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("agent"), id: EventId, payload: z.object({ detail: z.string().optional(), reason: AgentFailedReason }), ts: z.string(), type: z.literal("agent.failed") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("agent"), id: EventId, payload: z.object({}), ts: z.string(), type: z.literal("agent.lost") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("agent"), id: EventId, payload: z.object({ runtimeRef: RuntimeRefPayload }), ts: z.string(), type: z.literal("agent.process_adopted") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("agent"), id: EventId, payload: z.object({}), ts: z.string(), type: z.literal("agent.respawn_requested") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("agent"), id: EventId, payload: z.object({ externalRef: ExternalRef.nullable(), harnessName: z.string().optional(), promptHash: z.string().optional(), runtimeRef: RuntimeRefPayload, theme: TuiTheme.optional() }), ts: z.string(), type: z.literal("agent.respawned") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("agent"), id: EventId, payload: z.object({ detail: z.string().optional(), reason: RespawnRejectedReason }), ts: z.string(), type: z.literal("agent.respawn_rejected") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("agent"), id: EventId, payload: z.object({ fresh: z.boolean(), generation: z.number().int().min(1).max(9007199254740991), runtime: z.string().min(1).optional(), terminalId: z.string().regex(new RegExp("^term_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")) }), ts: z.string(), type: z.literal("agent.relaunch_requested") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("agent"), id: EventId, payload: z.object({ externalRef: ExternalRef.nullable(), harnessName: z.string().optional(), promptHash: z.string().optional(), runtimeRef: RuntimeRefPayload, theme: TuiTheme.optional() }), ts: z.string(), type: z.literal("agent.relaunched") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("agent"), id: EventId, payload: z.object({ detail: z.string().optional(), reason: RelaunchRejectedReason }), ts: z.string(), type: z.literal("agent.relaunch_rejected") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("agent"), id: EventId, payload: z.object({ externalRef: ExternalRef }), ts: z.string(), type: z.literal("agent.external_ref_updated") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("agent"), id: EventId, payload: z.object({ sessionId: z.string().min(1) }), ts: z.string(), type: z.literal("agent.transcript_recorded") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("agent"), id: EventId, payload: z.object({ signal: Signal }), ts: z.string(), type: z.literal("agent.signalled") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("agent"), id: EventId, payload: z.object({ confidence: z.number().min(0).max(1), detail: z.string().max(200).optional(), observedAt: Timestamp, resetsAt: Timestamp.optional(), source: ActivitySource, value: ActivityValue }), ts: z.string(), type: z.literal("agent.activity") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("agent"), id: EventId, payload: z.object({ contextUsedPercent: z.number().min(0).max(100).optional(), contextWindowTokens: z.number().int().min(1).max(9007199254740991).optional(), limits: z.array(UsageLimit).max(20).optional(), model: z.string().max(200).optional() }), ts: z.string(), type: z.literal("agent.usage") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("agent"), id: EventId, payload: z.object({ before: Usage.optional(), hook: CompactedHook.optional(), sign: CompactedSign }), ts: z.string(), type: z.literal("agent.compacted") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("agent"), id: EventId, payload: z.object({ exit: ExitStatus }), ts: z.string(), type: z.literal("agent.exited") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("agent"), id: EventId, payload: z.object({}), ts: z.string(), type: z.literal("agent.closing") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("agent"), id: EventId, payload: z.object({}), ts: z.string(), type: z.literal("agent.closed") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("terminal"), id: EventId, payload: z.object({ cwd: z.string(), environmentId: z.string().regex(new RegExp("^env_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), linkedAgentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable(), restartOf: z.string().regex(new RegExp("^term_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).optional(), runtime: z.string().min(1).optional(), theme: TuiTheme.optional() }), ts: z.string(), type: z.literal("terminal.opened") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("terminal"), id: EventId, payload: z.object({ runtimeRef: RuntimeRefPayload }), ts: z.string(), type: z.literal("terminal.running") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("terminal"), id: EventId, payload: z.object({ reason: TerminalFailedReason }), ts: z.string(), type: z.literal("terminal.failed") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("terminal"), id: EventId, payload: z.object({ runtimeRef: RuntimeRefPayload }), ts: z.string(), type: z.literal("terminal.process_adopted") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("terminal"), id: EventId, payload: z.object({}), ts: z.string(), type: z.literal("terminal.lost") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("terminal"), id: EventId, payload: z.object({}), ts: z.string(), type: z.literal("terminal.closing") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("terminal"), id: EventId, payload: z.object({ reason: TerminalClosedReason }), ts: z.string(), type: z.literal("terminal.closed") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("terminal"), id: EventId, payload: z.object({ command: z.string().max(200).nullable() }), ts: z.string(), type: z.literal("terminal.foreground_changed") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("terminal"), id: EventId, payload: z.object({ cwd: z.string() }), ts: z.string(), type: z.literal("terminal.cwd_changed") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("terminal"), id: EventId, payload: z.object({ protocol: z.array(z.string().refine(checks.wellFormed, checks.wellFormed.message).refine(checks.utf8AtMost32Bytes, checks.utf8AtMost32Bytes.message)).min(1).max(16) }), ts: z.string(), type: z.literal("terminal.needs_restart") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("terminal"), id: EventId, payload: z.object({}), ts: z.string(), type: z.literal("terminal.restart_cleared") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("terminal"), id: EventId, payload: z.object({}), ts: z.string(), type: z.literal("terminal.unlinked") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("terminal"), id: EventId, payload: z.object({ name: z.string().nullable() }), ts: z.string(), type: z.literal("terminal.renamed") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("terminal"), id: EventId, payload: z.object({ theme: TuiTheme }), ts: z.string(), type: z.literal("terminal.theme_changed") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("attachment"), id: EventId, payload: z.object({ mode: AttachmentMode, terminalId: z.string().regex(new RegExp("^term_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")) }), ts: z.string(), type: z.literal("attachment.started") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("attachment"), id: EventId, payload: z.object({ reason: AttachmentEndReason }), ts: z.string(), type: z.literal("attachment.ended") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("message"), id: EventId, payload: z.object({ agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), from: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).optional() }), ts: z.string(), type: z.literal("mailbox.queued") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("message"), id: EventId, payload: z.object({ promptId: z.string().optional() }), ts: z.string(), type: z.literal("mailbox.offered") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("message"), id: EventId, payload: z.object({}), ts: z.string(), type: z.literal("mailbox.emitted") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("message"), id: EventId, payload: z.object({ promptId: z.string() }), ts: z.string(), type: z.literal("mailbox.seen") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("message"), id: EventId, payload: z.object({}), ts: z.string(), type: z.literal("mailbox.delivered") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("message"), id: EventId, payload: z.object({ offline: z.boolean() }), ts: z.string(), type: z.literal("mailbox.accepted") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("message"), id: EventId, payload: z.object({ reason: UndeliverableReason }), ts: z.string(), type: z.literal("mailbox.undeliverable") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("observed_message"), id: EventId, payload: z.object({ accepted: z.boolean(), from: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), summary: z.string(), to: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), toolUseId: z.string() }), ts: z.string(), type: z.literal("message.observed") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("message"), id: EventId, payload: z.object({ reason: RequeueReason }), ts: z.string(), type: z.literal("mailbox.requeued") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("message"), id: EventId, payload: z.object({ computer: z.string().regex(new RegExp("^host_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), from: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), on: ComputerName, to: z.string() }), ts: z.string(), type: z.literal("message.sent_away") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("message"), id: EventId, payload: z.object({ state: AwayState }), ts: z.string(), type: z.literal("message.away_moved") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("attention"), id: EventId, payload: z.object({ agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), detail: ApprovalDetail.optional(), kind: AttentionKind.optional(), mainAgent: z.boolean(), messageId: z.string().regex(new RegExp("^msg_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).optional(), summary: z.string(), taskId: z.string().optional(), toolUseId: z.string().nullable() }), ts: z.string(), type: z.literal("attention.opened") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("attention"), id: EventId, payload: z.object({ decision: ApprovalDecision }), ts: z.string(), type: z.literal("attention.answered") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("attention"), id: EventId, payload: z.object({ reason: AttentionClosedReason }), ts: z.string(), type: z.literal("attention.closed") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("attention"), id: EventId, payload: z.object({}), ts: z.string(), type: z.literal("attention.reopened") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("device"), id: EventId, payload: z.object({ name: z.string() }), ts: z.string(), type: z.literal("device.paired") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("device"), id: EventId, payload: z.object({}), ts: z.string(), type: z.literal("device.revoked") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("notice"), id: EventId, payload: z.object({ device: NoticeDevice.nullable(), kind: z.string(), summary: z.string() }), ts: z.string(), type: z.literal("notice.opened") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("notice"), id: EventId, payload: z.object({ by: NoticeCloser, fromDevice: z.string().regex(new RegExp("^dev_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).optional(), reason: NoticeCloseReason }), ts: z.string(), type: z.literal("notice.closed") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("notice"), id: EventId, payload: z.object({ by: NoticeReopener, fromDevice: z.string().regex(new RegExp("^dev_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).optional() }), ts: z.string(), type: z.literal("notice.reopened") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("terminal"), id: EventId, payload: z.object({ attachmentId: z.string().regex(new RegExp("^att_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), epoch: z.number().int().min(1).max(9007199254740991) }), ts: z.string(), type: z.literal("lease.granted") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("task"), id: EventId, payload: z.object({ parentTaskId: z.string().regex(new RegExp("^task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable(), title: TaskTitle }), ts: z.string(), type: z.literal("task.created") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("task"), id: EventId, payload: z.object({ outcome: TaskOutcome }), ts: z.string(), type: z.literal("task.finished") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("task"), id: EventId, payload: z.object({}), ts: z.string(), type: z.literal("task.reopened") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("task"), id: EventId, payload: z.object({ delegatedFrom: z.string().regex(new RegExp("^asgn_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable(), ownerAgentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable() }), ts: z.string(), type: z.literal("task.owner_changed") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("task"), id: EventId, payload: z.object({ role: Preset.nullable() }), ts: z.string(), type: z.literal("task.noted") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("task"), id: EventId, payload: z.object({ putOff: z.boolean(), waitsOn: z.array(z.string().regex(new RegExp("^task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$"))) }), ts: z.string(), type: z.literal("task.set") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("task"), id: EventId, payload: z.object({ id: z.string().regex(new RegExp("^link_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")) }), ts: z.string(), type: z.literal("task.linked") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("task"), id: EventId, payload: z.object({ id: z.string().regex(new RegExp("^link_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")) }), ts: z.string(), type: z.literal("task.unlinked") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("assignment"), id: EventId, payload: z.object({ agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), role: Preset.nullable(), taskId: z.string().regex(new RegExp("^task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")) }), ts: z.string(), type: z.literal("assignment.granted") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("assignment"), id: EventId, payload: z.object({ reason: AssignmentEndedReason }), ts: z.string(), type: z.literal("assignment.ended") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("project"), id: EventId, payload: z.object({ folder: z.string(), name: z.string() }), ts: z.string(), type: z.literal("project.created") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("project"), id: EventId, payload: z.object({ folder: z.string() }), ts: z.string(), type: z.literal("project.folder_changed") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("project"), id: EventId, payload: z.object({ prefix: z.string() }), ts: z.string(), type: z.literal("project.prefix_chosen") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("project"), id: EventId, payload: z.object({ worktrees: z.boolean() }), ts: z.string(), type: z.literal("project.worktrees_set") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("project"), id: EventId, payload: z.object({ before: z.string().nullable() }), ts: z.string(), type: z.literal("project.moved") }), z.object({ actor: z.string(), causationId: EventId.nullable(), correlationId: z.string().nullable(), entityId: z.string(), entityType: z.literal("project"), id: EventId, payload: z.object({}), ts: z.string(), type: z.literal("project.forgotten") })]);
export type Event = z.infer<typeof Event>;

export const ListedMessage = z.discriminatedUnion("went", [z.object({ message: AgentMessage, went: z.literal("mailed") }), z.object({ message: ObservedRow, went: z.literal("observed") }), z.object({ message: AwayMessage, went: z.literal("away") })]);
export type ListedMessage = z.infer<typeof ListedMessage>;

export const ListedTask = z.discriminatedUnion("stands", [z.object({ stands: z.literal("held"), task: HeldTaskRow }), z.object({ stands: z.literal("available"), task: AvailableTaskRow }), z.object({ stands: z.literal("put_off"), task: AvailableTaskRow }), z.object({ stands: z.literal("finished"), task: FinishedTaskRow })]);
export type ListedTask = z.infer<typeof ListedTask>;

export const NeedsYouLists = z.object({ closed: z.array(NeedRow), open: z.array(NeedRow) });
export type NeedsYouLists = z.infer<typeof NeedsYouLists>;

export const PluginRow = z.object({ besideUnused: z.boolean(), changed: z.array(PluginChanged), confirmation: PluginConfirmation.nullable(), folder: z.string().nullable(), id: z.string(), leadsTo: z.string().nullable(), madeByOthers: z.array(PluginPageMaker), pages: z.array(z.string()), parts: z.array(PluginPartRow), problem: z.string().nullable(), state: PluginState, title: z.string().nullable(), wontRun: z.string().nullable() });
export type PluginRow = z.infer<typeof PluginRow>;

export const RecentFoldersView = z.object({ fields: RecentFoldersFields, lists: RecentFoldersLists });
export type RecentFoldersView = z.infer<typeof RecentFoldersView>;

export const RecordedEvent = z.discriminatedUnion("type", [z.object({ payload: z.object({ kind: EnvironmentKind }), type: z.literal("environment.registered") }), z.object({ payload: z.object({ harness: HarnessId, previous: z.string().nullable(), version: z.string().min(1) }), type: z.literal("environment.harness_version") }), z.object({ payload: z.object({ compactWindowTokens: z.number().int().min(100000).max(10000000).optional(), cwd: z.string(), effort: Effort.optional(), environmentId: z.string().regex(new RegExp("^env_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), harness: HarnessId, launchedBy: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).optional(), launcher: LauncherName.optional(), launcherDigest: z.string().optional(), model: ModelName.optional(), name: z.string().optional(), nameOrdinal: z.number().int().min(1).max(9007199254740991).optional(), permissionMode: PermissionMode.optional(), project: z.string(), promptHash: z.string().optional(), remote: RemoteWork.optional(), runtime: z.string().min(1).optional(), terminalId: z.string().regex(new RegExp("^term_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable() }), type: z.literal("agent.launched") }), z.object({ payload: z.object({ name: z.string(), previous: z.string() }), type: z.literal("agent.renamed") }), z.object({ payload: z.object({}), type: z.literal("agent.pinned") }), z.object({ payload: z.object({}), type: z.literal("agent.unpinned") }), z.object({ payload: z.object({ externalRef: ExternalRef.nullable(), harnessName: z.string().optional(), runtimeRef: RuntimeRefPayload.nullable(), theme: TuiTheme.optional() }), type: z.literal("agent.running") }), z.object({ payload: z.object({ sign: ReadySign }), type: z.literal("agent.ready") }), z.object({ payload: z.object({ detail: z.string().optional(), reason: AgentFailedReason }), type: z.literal("agent.failed") }), z.object({ payload: z.object({}), type: z.literal("agent.lost") }), z.object({ payload: z.object({ runtimeRef: RuntimeRefPayload }), type: z.literal("agent.process_adopted") }), z.object({ payload: z.object({}), type: z.literal("agent.respawn_requested") }), z.object({ payload: z.object({ externalRef: ExternalRef.nullable(), harnessName: z.string().optional(), launcherDigest: z.string().optional(), promptHash: z.string().optional(), runtimeRef: RuntimeRefPayload, theme: TuiTheme.optional() }), type: z.literal("agent.respawned") }), z.object({ payload: z.object({ detail: z.string().optional(), reason: RespawnRejectedReason }), type: z.literal("agent.respawn_rejected") }), z.object({ payload: z.object({ fresh: z.boolean(), generation: z.number().int().min(1).max(9007199254740991), runtime: z.string().min(1).optional(), terminalId: z.string().regex(new RegExp("^term_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")) }), type: z.literal("agent.relaunch_requested") }), z.object({ payload: z.object({ externalRef: ExternalRef.nullable(), harnessName: z.string().optional(), launcherDigest: z.string().optional(), promptHash: z.string().optional(), runtimeRef: RuntimeRefPayload, theme: TuiTheme.optional() }), type: z.literal("agent.relaunched") }), z.object({ payload: z.object({ detail: z.string().optional(), reason: RelaunchRejectedReason }), type: z.literal("agent.relaunch_rejected") }), z.object({ payload: z.object({ externalRef: ExternalRef }), type: z.literal("agent.external_ref_updated") }), z.object({ payload: z.object({ path: z.string().max(4096).regex(new RegExp("^\\/.*")), sessionId: z.string().min(1) }), type: z.literal("agent.transcript_recorded") }), z.object({ payload: z.object({ signal: Signal }), type: z.literal("agent.signalled") }), z.object({ payload: z.object({ confidence: z.number().min(0).max(1), detail: z.string().max(200).optional(), observedAt: Timestamp, resetsAt: Timestamp.optional(), source: ActivitySource, value: ActivityValue }), type: z.literal("agent.activity") }), z.object({ payload: z.object({ contextUsedPercent: z.number().min(0).max(100).optional(), contextUsedTokens: z.number().int().min(0).max(9007199254740991).optional(), contextWindowTokens: z.number().int().min(1).max(9007199254740991).optional(), effort: Effort.optional(), limits: z.array(UsageLimit).max(20).optional(), model: z.string().max(200).optional() }), type: z.literal("agent.usage") }), z.object({ payload: z.object({ before: Usage.optional(), hook: CompactedHook.optional(), sign: CompactedSign }), type: z.literal("agent.compacted") }), z.object({ payload: z.object({ exit: ExitStatus }), type: z.literal("agent.exited") }), z.object({ payload: z.object({}), type: z.literal("agent.closing") }), z.object({ payload: z.object({}), type: z.literal("agent.closed") }), z.object({ payload: z.object({ cwd: z.string(), environmentId: z.string().regex(new RegExp("^env_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), linkedAgentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable(), restartOf: z.string().regex(new RegExp("^term_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).optional(), runtime: z.string().min(1).optional(), theme: TuiTheme.optional() }), type: z.literal("terminal.opened") }), z.object({ payload: z.object({ runtimeRef: RuntimeRefPayload }), type: z.literal("terminal.running") }), z.object({ payload: z.object({ reason: TerminalFailedReason }), type: z.literal("terminal.failed") }), z.object({ payload: z.object({ runtimeRef: RuntimeRefPayload }), type: z.literal("terminal.process_adopted") }), z.object({ payload: z.object({}), type: z.literal("terminal.lost") }), z.object({ payload: z.object({}), type: z.literal("terminal.closing") }), z.object({ payload: z.object({ reason: TerminalClosedReason }), type: z.literal("terminal.closed") }), z.object({ payload: z.object({ command: z.string().max(200).nullable() }), type: z.literal("terminal.foreground_changed") }), z.object({ payload: z.object({ cwd: z.string() }), type: z.literal("terminal.cwd_changed") }), z.object({ payload: z.object({ protocol: z.array(z.string().refine(checks.wellFormed, checks.wellFormed.message).refine(checks.utf8AtMost32Bytes, checks.utf8AtMost32Bytes.message)).min(1).max(16) }), type: z.literal("terminal.needs_restart") }), z.object({ payload: z.object({}), type: z.literal("terminal.restart_cleared") }), z.object({ payload: z.object({}), type: z.literal("terminal.unlinked") }), z.object({ payload: z.object({ name: z.string().nullable() }), type: z.literal("terminal.renamed") }), z.object({ payload: z.object({ theme: TuiTheme }), type: z.literal("terminal.theme_changed") }), z.object({ payload: z.object({ mode: AttachmentMode, terminalId: z.string().regex(new RegExp("^term_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")) }), type: z.literal("attachment.started") }), z.object({ payload: z.object({ reason: AttachmentEndReason }), type: z.literal("attachment.ended") }), z.object({ payload: z.object({ agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), answers: z.string().regex(new RegExp("^attn_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).optional(), away: AwaySender.optional(), body: z.string(), composed: z.boolean().optional(), from: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).optional(), words: z.string().optional() }), type: z.literal("mailbox.queued") }), z.object({ payload: z.object({ promptId: z.string().optional() }), type: z.literal("mailbox.offered") }), z.object({ payload: z.object({}), type: z.literal("mailbox.emitted") }), z.object({ payload: z.object({ promptId: z.string() }), type: z.literal("mailbox.seen") }), z.object({ payload: z.object({}), type: z.literal("mailbox.delivered") }), z.object({ payload: z.object({ offline: z.boolean() }), type: z.literal("mailbox.accepted") }), z.object({ payload: z.object({ reason: UndeliverableReason }), type: z.literal("mailbox.undeliverable") }), z.object({ payload: z.object({ accepted: z.boolean(), cut: z.boolean().optional(), from: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), summary: z.string(), text: z.string(), to: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), toolUseId: z.string() }), type: z.literal("message.observed") }), z.object({ payload: z.object({ reason: RequeueReason }), type: z.literal("mailbox.requeued") }), z.object({ payload: z.object({ computer: z.string().regex(new RegExp("^host_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), from: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), on: ComputerName, to: z.string() }), type: z.literal("message.sent_away") }), z.object({ payload: z.object({ refused: AwayRefused.optional(), state: AwayState }), type: z.literal("message.away_moved") }), z.object({ payload: z.object({ agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), asks: z.array(AskedQuestion).optional(), detail: ApprovalDetail.optional(), kind: AttentionKind.optional(), mainAgent: z.boolean(), messageId: z.string().regex(new RegExp("^msg_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).optional(), summary: z.string(), taskId: z.string().optional(), toolUseId: z.string().nullable() }), type: z.literal("attention.opened") }), z.object({ payload: z.object({ because: z.string().optional(), decision: ApprovalDecision, reasonGiven: z.boolean().optional(), rules: z.string().optional() }), type: z.literal("attention.answered") }), z.object({ payload: z.object({ reason: AttentionClosedReason }), type: z.literal("attention.closed") }), z.object({ payload: z.object({}), type: z.literal("attention.reopened") }), z.object({ payload: z.object({ name: z.string() }), type: z.literal("device.paired") }), z.object({ payload: z.object({}), type: z.literal("device.revoked") }), z.object({ payload: z.object({ device: NoticeDevice.nullable(), kind: z.string(), summary: z.string() }), type: z.literal("notice.opened") }), z.object({ payload: z.object({ by: NoticeCloser, fromDevice: z.string().regex(new RegExp("^dev_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).optional(), reason: NoticeCloseReason }), type: z.literal("notice.closed") }), z.object({ payload: z.object({ by: NoticeReopener, fromDevice: z.string().regex(new RegExp("^dev_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).optional() }), type: z.literal("notice.reopened") }), z.object({ payload: z.object({ attachmentId: z.string().regex(new RegExp("^att_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), epoch: z.number().int().min(1).max(9007199254740991) }), type: z.literal("lease.granted") }), z.object({ payload: z.object({ brief: TaskBrief, parentTaskId: z.string().regex(new RegExp("^task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable(), title: TaskTitle }), type: z.literal("task.created") }), z.object({ payload: z.object({ note: z.string().nullable(), outcome: TaskOutcome }), type: z.literal("task.finished") }), z.object({ payload: z.object({ note: z.string().nullable() }), type: z.literal("task.reopened") }), z.object({ payload: z.object({ delegatedFrom: z.string().regex(new RegExp("^asgn_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable(), ownerAgentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable() }), type: z.literal("task.owner_changed") }), z.object({ payload: z.object({ role: Preset.nullable(), text: z.string() }), type: z.literal("task.noted") }), z.object({ payload: z.object({ putOff: z.boolean(), waitsOn: z.array(z.string().regex(new RegExp("^task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$"))) }), type: z.literal("task.set") }), z.object({ payload: z.object({ address: z.string(), id: z.string().regex(new RegExp("^link_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), labels: z.array(LinkLabel), name: z.string().nullable(), notReadSince: Timestamp.optional() }), type: z.literal("task.linked") }), z.object({ payload: z.object({ address: z.string(), id: z.string().regex(new RegExp("^link_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")) }), type: z.literal("task.unlinked") }), z.object({ payload: z.object({ agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), role: Preset.nullable(), taskId: z.string().regex(new RegExp("^task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")) }), type: z.literal("assignment.granted") }), z.object({ payload: z.object({ reason: AssignmentEndedReason }), type: z.literal("assignment.ended") }), z.object({ payload: z.object({ folder: z.string(), name: z.string() }), type: z.literal("project.created") }), z.object({ payload: z.object({ folder: z.string() }), type: z.literal("project.folder_changed") }), z.object({ payload: z.object({ prefix: z.string() }), type: z.literal("project.prefix_chosen") }), z.object({ payload: z.object({ worktrees: z.boolean() }), type: z.literal("project.worktrees_set") }), z.object({ payload: z.object({ before: z.string().nullable() }), type: z.literal("project.moved") }), z.object({ payload: z.object({}), type: z.literal("project.forgotten") })]);
export type RecordedEvent = z.infer<typeof RecordedEvent>;

export const Search = z.object({ counts: SearchCounts, elsewhere: z.array(SearchElsewhere), leftOut: z.number().int().min(0).max(9007199254740991), more: z.boolean(), nameCount: z.number().int().min(0).max(9007199254740991), names: z.array(SearchName).max(100), namesNext: z.string().nullable(), next: z.string().nullable(), outOfTime: z.boolean(), results: z.array(SearchResult).max(100) });
export type Search = z.infer<typeof Search>;

export const ShellListView = z.object({ fields: ShellListFields, lists: ShellListLists });
export type ShellListView = z.infer<typeof ShellListView>;

export const ShellPageLists = z.object({ shell: z.array(ShellRow) });
export type ShellPageLists = z.infer<typeof ShellPageLists>;

export const StartText = z.object({ key: Preset, parts: z.array(TextPart) });
export type StartText = z.infer<typeof StartText>;

export const TaskDetail = z.object({ assignments: z.array(Assignment), brief: z.string(), createdBy: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable(), finishedBy: Finisher.optional(), folder: z.string().optional(), id: z.string().regex(new RegExp("^task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), links: z.array(Link).default([]), note: z.string().nullable(), notes: z.array(TaskNote).default([]), parentShortId: z.string().regex(new RegExp("^[A-Z]{1,4}-[1-9][0-9]{0,8}$")).optional(), parentTaskId: z.string().regex(new RegExp("^task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable(), project: z.string().optional(), putOff: z.boolean().default(false), shortId: z.string().regex(new RegExp("^[A-Z]{1,4}-[1-9][0-9]{0,8}$")).optional(), state: TaskState, subtasks: z.array(Task), title: z.string(), waitsOn: z.array(Task).default([]) });
export type TaskDetail = z.infer<typeof TaskDetail>;

export const TaskPage = z.object({ fields: TaskPageFields, lists: TaskPageLists });
export type TaskPage = z.infer<typeof TaskPage>;

export const TasksLists = z.object({ available: z.array(AvailableTaskRow).max(100), finished: z.array(FinishedTaskRow).max(60), held: z.array(HeldTaskRow).max(100), putOff: z.array(AvailableTaskRow).max(60) });
export type TasksLists = z.infer<typeof TasksLists>;

export const UpdatesView = z.object({ fields: UpdatesFields, lists: UpdatesLists });
export type UpdatesView = z.infer<typeof UpdatesView>;

export const ViewResponse = z.object({ at: z.number().int().min(0).max(9007199254740991), body: ViewBody });
export type ViewResponse = z.infer<typeof ViewResponse>;

export const ViewServerFrame = z.discriminatedUnion("type", [z.object({ at: z.number().int().min(0).max(9007199254740991), body: ViewBody, gen: z.number().int().min(0).max(4294967295), sub: z.number().int().min(0).max(4294967295), type: z.literal("view") }), z.object({ at: z.number().int().min(0).max(9007199254740991), gen: z.number().int().min(0).max(4294967295), ops: z.array(ViewOp), sub: z.number().int().min(0).max(4294967295), type: z.literal("changes") }), z.object({ gen: z.number().int().min(0).max(4294967295), reason: GoneReason, sub: z.number().int().min(0).max(4294967295), type: z.literal("gone") }), z.object({ type: z.literal("pong") })]);
export type ViewServerFrame = z.infer<typeof ViewServerFrame>;

export const AgentListView = z.object({ fields: AgentListFields, lists: AgentListLists });
export type AgentListView = z.infer<typeof AgentListView>;

export const AgentMessagesResponse = z.object({ count: z.number().int().min(0).max(9007199254740991), messages: z.array(ListedMessage).max(40), next: z.number().int().min(0).max(9007199254740991).nullable() });
export type AgentMessagesResponse = z.infer<typeof AgentMessagesResponse>;

export const AgentPageLists = z.object({ agent: z.array(AgentCard), attention: z.array(NeedRow), live: z.array(AgentLive), observed: z.array(ObservedRow), shells: z.array(ShellRow) });
export type AgentPageLists = z.infer<typeof AgentPageLists>;

export const EventFrame = z.discriminatedUnion("type", [z.object({ event: Event, type: z.literal("event") }), z.object({ reason: ResetReason, type: z.literal("reset") })]);
export type EventFrame = z.infer<typeof EventFrame>;

export const NeedsYouView = z.object({ fields: NeedsYouFields, lists: NeedsYouLists });
export type NeedsYouView = z.infer<typeof NeedsYouView>;

export const PluginsLists = z.object({ changes: z.array(PluginChangeRow).max(20), plugins: z.array(PluginRow) });
export type PluginsLists = z.infer<typeof PluginsLists>;

export const ShellPage = z.object({ fields: ShellPageFields, lists: ShellPageLists });
export type ShellPage = z.infer<typeof ShellPage>;

export const StartTextsResponse = z.object({ minimal: z.string(), own: z.string(), presets: z.array(StartText), reminders: Reminders, shared: z.array(TextPiece), tools: z.array(HarnessVerbs), worktree: z.array(TextPiece) });
export type StartTextsResponse = z.infer<typeof StartTextsResponse>;

export const StateSnapshot = z.object({ agents: z.array(Agent), assignments: z.array(Assignment).default([]), attention: z.array(Attention), environments: z.array(Environment), epoch: z.string(), eventId: z.number().int().min(0).max(9007199254740991), messages: z.array(Message), notices: z.array(Notice).default([]), observed: z.array(ObservedMessage).default([]), shells: z.array(Shell).default([]), tasks: z.array(Task).default([]) });
export type StateSnapshot = z.infer<typeof StateSnapshot>;

export const TaskList = z.object({ count: z.number().int().min(0).max(9007199254740991), next: z.string().nullable(), tasks: z.array(ListedTask).max(100) });
export type TaskList = z.infer<typeof TaskList>;

export const TasksView = z.object({ fields: TasksFields, lists: TasksLists });
export type TasksView = z.infer<typeof TasksView>;

export const WaitResponse = z.object({ agent: Agent.optional(), replyId: z.string().regex(new RegExp("^msg_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).optional(), said: z.string(), shell: Shell.optional(), verdict: WaitVerdict });
export type WaitResponse = z.infer<typeof WaitResponse>;

export const AgentPage = z.object({ fields: AgentPageFields, lists: AgentPageLists });
export type AgentPage = z.infer<typeof AgentPage>;

export const PluginsView = z.object({ fields: PluginsFields, lists: PluginsLists });
export type PluginsView = z.infer<typeof PluginsView>;

export const EVENTS = {
  "agent.activity": { entity: "agent", payload: z.object({ confidence: z.number().min(0).max(1), detail: z.string().max(200).optional(), observedAt: Timestamp, resetsAt: Timestamp.optional(), source: ActivitySource, value: ActivityValue }) },
  "agent.closed": { entity: "agent", payload: z.object({}) },
  "agent.closing": { entity: "agent", payload: z.object({}) },
  "agent.compacted": { entity: "agent", payload: z.object({ before: Usage.optional(), hook: CompactedHook.optional(), sign: CompactedSign }) },
  "agent.exited": { entity: "agent", payload: z.object({ exit: ExitStatus }) },
  "agent.external_ref_updated": { entity: "agent", payload: z.object({ externalRef: ExternalRef }) },
  "agent.failed": { entity: "agent", payload: z.object({ detail: z.string().optional(), reason: AgentFailedReason }) },
  "agent.launched": { entity: "agent", payload: z.object({ compactWindowTokens: z.number().int().min(100000).max(10000000).optional(), cwd: z.string(), effort: Effort.optional(), environmentId: z.string().regex(new RegExp("^env_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), harness: HarnessId, launchedBy: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).optional(), launcher: LauncherName.optional(), launcherDigest: z.string().optional(), model: ModelName.optional(), name: z.string().optional(), nameOrdinal: z.number().int().min(1).max(9007199254740991).optional(), permissionMode: PermissionMode.optional(), project: z.string(), promptHash: z.string().optional(), remote: RemoteWork.optional(), runtime: z.string().min(1).optional(), terminalId: z.string().regex(new RegExp("^term_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable() }), streamed: z.object({ compactWindowTokens: z.number().int().min(100000).max(10000000).optional(), cwd: z.string(), environmentId: z.string().regex(new RegExp("^env_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), harness: HarnessId, launchedBy: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).optional(), name: z.string().optional(), nameOrdinal: z.number().int().min(1).max(9007199254740991).optional(), project: z.string(), promptHash: z.string().optional(), runtime: z.string().min(1).optional(), terminalId: z.string().regex(new RegExp("^term_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable() }) },
  "agent.lost": { entity: "agent", payload: z.object({}) },
  "agent.pinned": { entity: "agent", payload: z.object({}) },
  "agent.process_adopted": { entity: "agent", payload: z.object({ runtimeRef: RuntimeRefPayload }) },
  "agent.ready": { entity: "agent", payload: z.object({ sign: ReadySign }) },
  "agent.relaunch_rejected": { entity: "agent", payload: z.object({ detail: z.string().optional(), reason: RelaunchRejectedReason }) },
  "agent.relaunch_requested": { entity: "agent", payload: z.object({ fresh: z.boolean(), generation: z.number().int().min(1).max(9007199254740991), runtime: z.string().min(1).optional(), terminalId: z.string().regex(new RegExp("^term_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")) }) },
  "agent.relaunched": { entity: "agent", payload: z.object({ externalRef: ExternalRef.nullable(), harnessName: z.string().optional(), launcherDigest: z.string().optional(), promptHash: z.string().optional(), runtimeRef: RuntimeRefPayload, theme: TuiTheme.optional() }), streamed: z.object({ externalRef: ExternalRef.nullable(), harnessName: z.string().optional(), promptHash: z.string().optional(), runtimeRef: RuntimeRefPayload, theme: TuiTheme.optional() }) },
  "agent.renamed": { entity: "agent", payload: z.object({ name: z.string(), previous: z.string() }) },
  "agent.respawn_rejected": { entity: "agent", payload: z.object({ detail: z.string().optional(), reason: RespawnRejectedReason }) },
  "agent.respawn_requested": { entity: "agent", payload: z.object({}) },
  "agent.respawned": { entity: "agent", payload: z.object({ externalRef: ExternalRef.nullable(), harnessName: z.string().optional(), launcherDigest: z.string().optional(), promptHash: z.string().optional(), runtimeRef: RuntimeRefPayload, theme: TuiTheme.optional() }), streamed: z.object({ externalRef: ExternalRef.nullable(), harnessName: z.string().optional(), promptHash: z.string().optional(), runtimeRef: RuntimeRefPayload, theme: TuiTheme.optional() }) },
  "agent.running": { entity: "agent", payload: z.object({ externalRef: ExternalRef.nullable(), harnessName: z.string().optional(), runtimeRef: RuntimeRefPayload.nullable(), theme: TuiTheme.optional() }) },
  "agent.signalled": { entity: "agent", payload: z.object({ signal: Signal }) },
  "agent.transcript_recorded": { entity: "agent", payload: z.object({ path: z.string().max(4096).regex(new RegExp("^\\/.*")), sessionId: z.string().min(1) }), streamed: z.object({ sessionId: z.string().min(1) }) },
  "agent.unpinned": { entity: "agent", payload: z.object({}) },
  "agent.usage": { entity: "agent", payload: z.object({ contextUsedPercent: z.number().min(0).max(100).optional(), contextUsedTokens: z.number().int().min(0).max(9007199254740991).optional(), contextWindowTokens: z.number().int().min(1).max(9007199254740991).optional(), effort: Effort.optional(), limits: z.array(UsageLimit).max(20).optional(), model: z.string().max(200).optional() }), streamed: z.object({ contextUsedPercent: z.number().min(0).max(100).optional(), contextWindowTokens: z.number().int().min(1).max(9007199254740991).optional(), limits: z.array(UsageLimit).max(20).optional(), model: z.string().max(200).optional() }) },
  "assignment.ended": { entity: "assignment", payload: z.object({ reason: AssignmentEndedReason }) },
  "assignment.granted": { entity: "assignment", payload: z.object({ agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), role: Preset.nullable(), taskId: z.string().regex(new RegExp("^task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")) }) },
  "attachment.ended": { entity: "attachment", payload: z.object({ reason: AttachmentEndReason }) },
  "attachment.started": { entity: "attachment", payload: z.object({ mode: AttachmentMode, terminalId: z.string().regex(new RegExp("^term_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")) }) },
  "attention.answered": { entity: "attention", payload: z.object({ because: z.string().optional(), decision: ApprovalDecision, reasonGiven: z.boolean().optional(), rules: z.string().optional() }), streamed: z.object({ decision: ApprovalDecision }) },
  "attention.closed": { entity: "attention", payload: z.object({ reason: AttentionClosedReason }) },
  "attention.opened": { entity: "attention", payload: z.object({ agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), asks: z.array(AskedQuestion).optional(), detail: ApprovalDetail.optional(), kind: AttentionKind.optional(), mainAgent: z.boolean(), messageId: z.string().regex(new RegExp("^msg_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).optional(), summary: z.string(), taskId: z.string().optional(), toolUseId: z.string().nullable() }), streamed: z.object({ agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), detail: ApprovalDetail.optional(), kind: AttentionKind.optional(), mainAgent: z.boolean(), messageId: z.string().regex(new RegExp("^msg_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).optional(), summary: z.string(), taskId: z.string().optional(), toolUseId: z.string().nullable() }) },
  "attention.reopened": { entity: "attention", payload: z.object({}) },
  "device.paired": { entity: "device", payload: z.object({ name: z.string() }) },
  "device.revoked": { entity: "device", payload: z.object({}) },
  "environment.harness_version": { entity: "environment", payload: z.object({ harness: HarnessId, previous: z.string().nullable(), version: z.string().min(1) }) },
  "environment.registered": { entity: "environment", payload: z.object({ kind: EnvironmentKind }) },
  "lease.granted": { entity: "terminal", payload: z.object({ attachmentId: z.string().regex(new RegExp("^att_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), epoch: z.number().int().min(1).max(9007199254740991) }) },
  "mailbox.accepted": { entity: "message", payload: z.object({ offline: z.boolean() }) },
  "mailbox.delivered": { entity: "message", payload: z.object({}) },
  "mailbox.emitted": { entity: "message", payload: z.object({}) },
  "mailbox.offered": { entity: "message", payload: z.object({ promptId: z.string().optional() }) },
  "mailbox.queued": { entity: "message", payload: z.object({ agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), answers: z.string().regex(new RegExp("^attn_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).optional(), away: AwaySender.optional(), body: z.string(), composed: z.boolean().optional(), from: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).optional(), words: z.string().optional() }), streamed: z.object({ agentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), from: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).optional() }) },
  "mailbox.requeued": { entity: "message", payload: z.object({ reason: RequeueReason }) },
  "mailbox.seen": { entity: "message", payload: z.object({ promptId: z.string() }) },
  "mailbox.undeliverable": { entity: "message", payload: z.object({ reason: UndeliverableReason }) },
  "message.away_moved": { entity: "message", payload: z.object({ refused: AwayRefused.optional(), state: AwayState }), streamed: z.object({ state: AwayState }) },
  "message.observed": { entity: "observed_message", payload: z.object({ accepted: z.boolean(), cut: z.boolean().optional(), from: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), summary: z.string(), text: z.string(), to: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), toolUseId: z.string() }), streamed: z.object({ accepted: z.boolean(), from: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), summary: z.string(), to: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), toolUseId: z.string() }) },
  "message.sent_away": { entity: "message", payload: z.object({ computer: z.string().regex(new RegExp("^host_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), from: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), on: ComputerName, to: z.string() }) },
  "notice.closed": { entity: "notice", payload: z.object({ by: NoticeCloser, fromDevice: z.string().regex(new RegExp("^dev_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).optional(), reason: NoticeCloseReason }) },
  "notice.opened": { entity: "notice", payload: z.object({ device: NoticeDevice.nullable(), kind: z.string(), summary: z.string() }) },
  "notice.reopened": { entity: "notice", payload: z.object({ by: NoticeReopener, fromDevice: z.string().regex(new RegExp("^dev_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).optional() }) },
  "project.created": { entity: "project", payload: z.object({ folder: z.string(), name: z.string() }) },
  "project.folder_changed": { entity: "project", payload: z.object({ folder: z.string() }) },
  "project.forgotten": { entity: "project", payload: z.object({}) },
  "project.moved": { entity: "project", payload: z.object({ before: z.string().nullable() }) },
  "project.prefix_chosen": { entity: "project", payload: z.object({ prefix: z.string() }) },
  "project.worktrees_set": { entity: "project", payload: z.object({ worktrees: z.boolean() }) },
  "task.created": { entity: "task", payload: z.object({ brief: TaskBrief, parentTaskId: z.string().regex(new RegExp("^task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable(), title: TaskTitle }), streamed: z.object({ parentTaskId: z.string().regex(new RegExp("^task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable(), title: TaskTitle }) },
  "task.finished": { entity: "task", payload: z.object({ note: z.string().nullable(), outcome: TaskOutcome }), streamed: z.object({ outcome: TaskOutcome }) },
  "task.linked": { entity: "task", payload: z.object({ address: z.string(), id: z.string().regex(new RegExp("^link_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), labels: z.array(LinkLabel), name: z.string().nullable(), notReadSince: Timestamp.optional() }), streamed: z.object({ id: z.string().regex(new RegExp("^link_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")) }) },
  "task.noted": { entity: "task", payload: z.object({ role: Preset.nullable(), text: z.string() }), streamed: z.object({ role: Preset.nullable() }) },
  "task.owner_changed": { entity: "task", payload: z.object({ delegatedFrom: z.string().regex(new RegExp("^asgn_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable(), ownerAgentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable() }) },
  "task.reopened": { entity: "task", payload: z.object({ note: z.string().nullable() }), streamed: z.object({}) },
  "task.set": { entity: "task", payload: z.object({ putOff: z.boolean(), waitsOn: z.array(z.string().regex(new RegExp("^task_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$"))) }) },
  "task.unlinked": { entity: "task", payload: z.object({ address: z.string(), id: z.string().regex(new RegExp("^link_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")) }), streamed: z.object({ id: z.string().regex(new RegExp("^link_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")) }) },
  "terminal.closed": { entity: "terminal", payload: z.object({ reason: TerminalClosedReason }) },
  "terminal.closing": { entity: "terminal", payload: z.object({}) },
  "terminal.cwd_changed": { entity: "terminal", payload: z.object({ cwd: z.string() }) },
  "terminal.failed": { entity: "terminal", payload: z.object({ reason: TerminalFailedReason }) },
  "terminal.foreground_changed": { entity: "terminal", payload: z.object({ command: z.string().max(200).nullable() }) },
  "terminal.lost": { entity: "terminal", payload: z.object({}) },
  "terminal.needs_restart": { entity: "terminal", payload: z.object({ protocol: z.array(z.string().refine(checks.wellFormed, checks.wellFormed.message).refine(checks.utf8AtMost32Bytes, checks.utf8AtMost32Bytes.message)).min(1).max(16) }) },
  "terminal.opened": { entity: "terminal", payload: z.object({ cwd: z.string(), environmentId: z.string().regex(new RegExp("^env_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")), linkedAgentId: z.string().regex(new RegExp("^agent_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).nullable(), restartOf: z.string().regex(new RegExp("^term_[0-9a-f]{12}7[0-9a-f]{3}[89ab][0-9a-f]{15}$")).optional(), runtime: z.string().min(1).optional(), theme: TuiTheme.optional() }) },
  "terminal.process_adopted": { entity: "terminal", payload: z.object({ runtimeRef: RuntimeRefPayload }) },
  "terminal.renamed": { entity: "terminal", payload: z.object({ name: z.string().nullable() }) },
  "terminal.restart_cleared": { entity: "terminal", payload: z.object({}) },
  "terminal.running": { entity: "terminal", payload: z.object({ runtimeRef: RuntimeRefPayload }) },
  "terminal.theme_changed": { entity: "terminal", payload: z.object({ theme: TuiTheme }) },
  "terminal.unlinked": { entity: "terminal", payload: z.object({}) },
} as const;
