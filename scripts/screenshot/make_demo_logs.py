# Writes fake Claude Code session logs for the README screenshot.
# Usage: make_demo_logs.py <output-dir>
import json, random, os, sys
random.seed(7)
out = sys.argv[1]
os.makedirs(out, exist_ok=True)
models = ["claude-sonnet-4-5-20250929", "claude-opus-4-5-20251101", "claude-haiku-4-5-20251001"]
weights = [0.6, 0.25, 0.15]
n = 0
for s in range(14):
    day = 3 + s * 2
    lines = []
    for i in range(random.randint(8, 20)):
        n += 1
        m = random.choices(models, weights)[0]
        rec = {"type": "assistant",
               "timestamp": "2026-11-%02dT%02d:%02d:00Z" % (day, 9 + i // 4, (i * 7) % 60),
               "sessionId": "demo-session-%02d" % s, "requestId": "req_%04d" % n,
               "cwd": "/home/alex/projects/demo",
               "message": {"id": "msg_%04d" % n, "model": m,
                           "usage": {"input_tokens": random.randint(400, 6000),
                                     "output_tokens": random.randint(200, 3000),
                                     "cache_read_input_tokens": random.randint(5000, 60000),
                                     "cache_creation_input_tokens": random.randint(0, 8000)}}}
        lines.append(json.dumps(rec))
    with open(os.path.join(out, "session-%02d.jsonl" % s), "w") as f:
        f.write("\n".join(lines) + "\n")
