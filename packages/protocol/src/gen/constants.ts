// The protocol's constants. Written by `cargo xtask schema`, and held to it by its
// `--check`: don't edit it by hand.

export const AGENT_NAME_MAX = 40;

export const BUILTIN_PRESETS = ["lead","worker","reviewer"] as const;

export const EVENT_FRAME_MAX_BYTES = 1024;

export const HARNESS_IDS = ["claude-code","codex","opencode"] as const;

export const HISTORY_LINES = 10000;

export const HOLDER_ERROR_CODES = ["unknown-request","stale-generation","out-of-range","invalid","no-shared-version","not-writer","input-full","exited","snapshot-too-large","failed","running","unavailable","not-ready"] as const;

export const HOLDER_MAX_HISTORY_LINES = 100000;

export const HOLDER_MAX_REPLY_BYTES = 67108864;

export const HOLDER_MAX_REQUEST_BYTES = 1048576;

export const HOLDER_PROTOCOL_VERSION = "1.9";

export const HOOK_PROTOCOL_VERSION = "1.0";

export const HOOK_REPLY_TYPE = "application/vnd.bazhen.hook-reply";

export const MAX_ROWS = 1000;

export const MESSAGE_WAIT_MAX_MESSAGES = 100;

export const MESSAGE_WAIT_MAX_MS = 600000;

export const PAGE_MAX_BYTES = 10485760;

export const REMOTE_VERSION = 1;

export const STREAM_FRAME_MAX_BYTES = 1048576;

export const TERMINAL_COLOURS = {"dark":{"background":"#0d1110","text":"#d7dfda"},"light":{"background":"#fcfcfa","text":"#15171a"}} as const;

export const VIEW_SUBS_PER_SOCKET = 64;

export const VISIBILITY_HEARTBEAT_MS = 30000;
