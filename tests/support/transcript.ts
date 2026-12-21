// Gives an agent's Claude Code session a conversation to resume, for tests whose agents never
// reach a model: a transcript on disk, named by a hook of that session.

import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { postHook } from "./hooks.ts";

export async function giveTranscript(
  home: string,
  agentId: string,
  sessionId: string,
): Promise<void> {
  const transcript = join(home, `${sessionId}.jsonl`);
  writeFileSync(transcript, `${JSON.stringify({ type: "user", sessionId })}\n`);
  await postHook(home, agentId, "UserPromptSubmit", {
    session_id: sessionId,
    transcript_path: transcript,
    prompt: "",
    prompt_id: "p-1",
  });
}
