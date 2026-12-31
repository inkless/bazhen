// A page and a socket in Bazhen's place, and the app with the probe beside it.
import { spawn } from "node:child_process";
import { mkdirSync, rmSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const at = (path) => fileURLToPath(new URL(path, import.meta.url));
const PAGE = `<!doctype html><meta charset="utf-8"><title>Bazhen</title>
<meta name="theme-color" content="#ffffff">
<style>body { font: 16px/1.5 sans-serif; margin: 24px }</style><h1>Stand-in</h1>
<textarea id="terminal" rows="4" cols="60"></textarea>
<nav>needle and needle</nav>
<iframe title="A document" sandbox="" srcdoc="<p>one needle</p><p>two nee<b>dle</b>s</p>"></iframe>
<script>
  window.asked = [];
  let tell = null;
  let from = null;
  addEventListener("bazhen-find", ({ detail }) => {
    if (detail.is === "wait") { tell = detail.tell; return; }
    window.asked.push(detail.is === "done" ? "done " + detail.hadKeyboard : detail.is);
    document.querySelector("nav").inert = detail.is === "look";
    if (detail.is === "done" && detail.hadKeyboard) from?.focus();
  });
  window.finds = async () => {
    if (document.hasFocus()) { from = document.activeElement; from.blur(); }
    while (tell === null) await new Promise((next) => setTimeout(next, 10));
    const to = tell;
    tell = null;
    to({ is: "open", x: 500, y: 20, width: 364 });
  };
  addEventListener("keydown", (event) => {
    if (event.metaKey && event.key === "f") { event.preventDefault(); window.finds(); }
  }, { capture: true });
</script>`;
const server = createServer((asked, answer) => {
  answer.writeHead(asked.url.startsWith("/v1/") ? 200 : 200, {
    "content-type": "text/html; charset=utf-8",
  });
  answer.end(asked.url === "/v1/keys" ? '{"app":[]}' : PAGE);
});
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
const page = `http://127.0.0.1:${server.address().port}`;
const run = join(tmpdir(), "bazhen");
rmSync(run, { recursive: true, force: true });
mkdirSync(run, { recursive: true, mode: 0o700 });
const daemon = createServer((asked, answer) => {
  if (asked.url === "/v1/pass/desktop") answer.writeHead(404).end();
  else
    answer.end(
      JSON.stringify({
        status: "ok",
        protocolId: "a",
        v: 1,
        page,
        daemonId: `host_${"0".repeat(32)}`,
        computerName: "PC",
      }),
    );
});
await new Promise((resolve) => daemon.listen(join(run, "bazhen.sock"), resolve));
const program = at(
  "../apps/electron/node_modules/electron/dist/Electron.app/Contents/MacOS/Electron",
);
const child = spawn(program, ["-r", at("probe.mjs"), at("../apps/electron")], { stdio: "inherit" });
child.on("exit", (code) => process.exit(code ?? 1));
