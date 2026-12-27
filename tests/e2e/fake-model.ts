import { createServer, type ServerResponse } from "node:http";

/** What the model does in one turn: says `text`, or calls the tool `name` with `input`. */
export type Reply = string | { readonly name: string; readonly input: object };

/** The page's own question, whose list ends with a line to type another answer on. */
export const ASKS: Reply = {
  name: "AskUserQuestion",
  input: {
    questions: [
      {
        question: "Which database should it use?",
        header: "Database",
        multiSelect: false,
        options: [
          { label: "Postgres", description: "A server" },
          { label: "SQLite", description: "A file" },
        ],
      },
    ],
  },
};

const part = (value: unknown, name: string): unknown => Reflect.get(Object(value), name);
const list = (value: unknown): readonly unknown[] => (Array.isArray(value) ? value : []);

/** The text of a message's content, each of its blocks on lines of its own. */
const textOf = (content: unknown): string =>
  typeof content === "string"
    ? content
    : list(content)
        .map((block) => {
          const text = part(block, "text");
          return typeof text === "string" ? text : textOf(part(block, "content"));
        })
        .join("\n");

/** Writes `reply` as the stream of events the API sends. */
function stream(response: ServerResponse, model: unknown, reply: Reply) {
  const id = crypto.randomUUID().replaceAll("-", "");
  const isText = typeof reply === "string";
  const usage = { input_tokens: 10, output_tokens: 5 };
  const message = { id: `msg_${id}`, type: "message", role: "assistant", model, content: [] };
  const events = [
    { type: "message_start", message: { ...message, stop_reason: null, usage } },
    {
      type: "content_block_start",
      index: 0,
      content_block: isText
        ? { type: "text", text: "" }
        : { type: "tool_use", id: `toolu_${id}`, name: reply.name, input: {} },
    },
    {
      type: "content_block_delta",
      index: 0,
      delta: isText
        ? { type: "text_delta", text: reply }
        : { type: "input_json_delta", partial_json: JSON.stringify(reply.input) },
    },
    { type: "content_block_stop", index: 0 },
    {
      type: "message_delta",
      delta: { stop_reason: isText ? "end_turn" : "tool_use", stop_sequence: null },
      usage,
    },
    { type: "message_stop" },
  ];
  response.writeHead(200, { "content-type": "text/event-stream" });
  response.end(
    events.map((event) => `event: ${event.type}\ndata: ${JSON.stringify(event)}\n\n`).join(""),
  );
}

export interface FakeModel {
  readonly url: string;
  /** What each turn's latest message from the person's side said, in order. */
  readonly told: readonly string[];
  /** Holds the next turn's reply until the function it gives is called with one. */
  readonly holdNext: () => (reply: Reply) => void;
  readonly stop: () => void;
}

/**
 * A model for a real Claude Code, whose every turn says "ok" unless the test holds it, so that what
 * the agent is doing is the test's to say.
 */
export async function fakeModel(): Promise<FakeModel> {
  const told: string[] = [];
  const held: Promise<Reply>[] = [];
  const server = createServer((request, response) => {
    let text = "";
    request.on("data", (data: Buffer) => (text += data.toString()));
    request.on("end", () => {
      const body: unknown = JSON.parse(text === "" ? "{}" : text);
      const model = part(body, "model");
      // Claude Code also asks for a title and the like, which has no tools.
      if (list(part(body, "tools")).every((tool) => part(tool, "name") !== "Bash")) {
        stream(response, model, "ok");
        return;
      }
      const latest = list(part(body, "messages")).findLast((one) => part(one, "role") === "user");
      told.push(textOf(part(latest, "content")));
      void (held.shift() ?? Promise.resolve("ok")).then((reply) => stream(response, model, reply));
    });
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const address = server.address();
  if (typeof address !== "object" || address === null) throw new Error("the fake has no port");
  return {
    url: `http://127.0.0.1:${address.port}`,
    told,
    holdNext() {
      const { promise, resolve } = Promise.withResolvers<Reply>();
      held.push(promise);
      return resolve;
    },
    stop() {
      server.close();
      server.closeAllConnections();
    },
  };
}
