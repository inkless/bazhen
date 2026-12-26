"""Whether Codex's app-server ends a sandboxed command once its turn is interrupted and its thread
cleaned. A fake model on localhost; no account. usage: probe.py <codex>"""
import http.server, json, os, subprocess, sys, tempfile, threading, time, uuid

CODEX = sys.argv[1]
ROOT = tempfile.mkdtemp(dir="/tmp")
HOME, WORK = ROOT + "/home", ROOT + "/work"
os.makedirs(HOME)
os.makedirs(WORK)


def item_events(item):
    return [{"type": "response.output_item.added", "output_index": 0, "item": item},
            {"type": "response.output_item.done", "output_index": 0, "item": item}]


class Model(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self): self.send_response(404); self.end_headers()
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["content-length"])))
        users = [i for i in body["input"] if i.get("role") == "user"]
        text = "".join(p.get("text", "") for p in users[-1]["content"])
        args = json.dumps({"cmd": text, "yield_time_ms": 30000})
        events = item_events({"type": "function_call", "id": "fc_" + uuid.uuid4().hex, "status": "completed",
                              "call_id": "call_" + uuid.uuid4().hex, "name": "exec_command", "arguments": args})
        rid = "resp_" + uuid.uuid4().hex
        usage = {"input_tokens": 1, "input_tokens_details": {"cached_tokens": 0}, "output_tokens": 1,
                 "output_tokens_details": {"reasoning_tokens": 0}, "total_tokens": 2}
        events = [{"type": "response.created", "response": {"id": rid, "status": "in_progress"}}, *events,
                  {"type": "response.completed", "response": {"id": rid, "status": "completed", "usage": usage}}]
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.end_headers()
        for e in events: self.wfile.write(f"event: {e['type']}\ndata: {json.dumps(e)}\n\n".encode())


server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Model)
threading.Thread(target=server.serve_forever, daemon=True).start()
open(HOME + "/config.toml", "w").write(f'''model = "fake-model"
model_provider = "fake"
approval_policy = "never"
check_for_update_on_startup = false
[model_providers.fake]
name = "fake"
base_url = "http://127.0.0.1:{server.server_port}/v1"
wire_api = "responses"
env_key = "FAKE_KEY"
requires_openai_auth = false
[features]
plugins = false
''')
open(WORK + "/ticks.sh", "w").write("i=0; while [ $i -lt 1000 ]; do echo x >> $1; sleep 0.01; i=$((i+1)); done\n")
env = {"HOME": ROOT, "CODEX_HOME": HOME, "FAKE_KEY": "k", "PATH": "/usr/bin:/bin"}
app = subprocess.Popen([CODEX, "app-server"], cwd=WORK, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                       stderr=subprocess.DEVNULL, text=True)
answers, last = {}, 0


def read():
    for line in app.stdout:
        m = json.loads(line)
        if "id" in m and "method" not in m: answers[m["id"]] = m


def ask(method, params):
    global last
    last += 1
    app.stdin.write(json.dumps({"id": last, "method": method, "params": params}) + "\n")
    app.stdin.flush()
    until = time.time() + 15
    while last not in answers and time.time() < until: time.sleep(0.005)
    m = answers.get(last, {"error": "no answer"})
    return m.get("result", m.get("error"))


def lines(name):
    try: return open(f"{WORK}/{name}").read().count("\n")
    except OSError: return 0


def label(pid):
    try: return open(f"/proc/{pid}/attr/current").read().strip("\0\n")
    except OSError as e: return f"unreadable ({e.strerror})"


def chain(name):
    for pid in sorted((p for p in os.listdir("/proc") if p.isdigit()), key=int):
        try:
            argv = open(f"/proc/{pid}/cmdline").read().split("\0")
            stat = open(f"/proc/{pid}/stat").read().rsplit(")", 1)[1].split()
        except OSError: continue
        if name in " ".join(argv) and pid != str(os.getpid()):
            print(f"    pid {pid} parent {stat[1]} group {stat[2]} session {stat[3]} {os.path.basename(argv[0])}, AppArmor: {label(pid)}")


threading.Thread(target=read, daemon=True).start()
ask("initialize", {"clientInfo": {"name": "probe", "version": "0"}, "capabilities": {"experimentalApi": True}})
app.stdin.write('{"method":"initialized"}\n')
app.stdin.flush()
print(subprocess.run([CODEX, "--version"], env=env, capture_output=True, text=True).stdout.strip(), flush=True)
for n in range(3):
    name = f"ticks-{n}"
    thread = ask("thread/start", {"cwd": WORK})["thread"]["id"]
    ask("turn/start", {"threadId": thread, "sandboxPolicy": {"type": "workspaceWrite", "writableRoots": [WORK]},
                       "input": [{"type": "text", "text": f"sh ticks.sh {name}"}]})
    until = time.time() + 15
    while lines(name) < 5 and time.time() < until: time.sleep(0.02)
    print(f"  run {n}: running, {lines(name)} lines")
    chain(name)
    print("    interrupt:", ask("turn/interrupt", {"threadId": thread, "turnId": ""}),
          "clean:", ask("thread/backgroundTerminals/clean", {"threadId": thread}))
    time.sleep(1)
    before = lines(name)
    time.sleep(1)
    print(f"    RESULT: {'STILL WRITING' if lines(name) > before else 'ended'}; left:")
    chain(name)
    sys.stdout.flush()
app.terminate()
