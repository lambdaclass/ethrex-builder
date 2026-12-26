"""Records blocks with their receipts, call traces and logs, for `reroute`.

`python3 tools/record_traces.py <first block> <count> <directory>`. TRACE_RPC names an endpoint that
serves debug_traceBlockByNumber.
"""
import gzip, json, os, sys, time, urllib.request
URL = os.environ.get("TRACE_RPC", "https://eth.drpc.org")
def ask(method, params):
    for wait in (2, 5, 10, 20, 40, 60):
        try:
            body = json.dumps(dict(jsonrpc="2.0", id=1, method=method, params=params)).encode()
            request = urllib.request.Request(URL, body, {"content-type": "application/json", "user-agent": "curl/8"})
            answer = json.load(urllib.request.urlopen(request, timeout=60))
            if answer.get("result") is not None: return answer["result"]
            why = answer
        except Exception as error: why = error
        print("retry", str(why)[:200], flush=True); time.sleep(wait)
    raise SystemExit(f"no answer: {why}")
first, count, out = int(sys.argv[1]), int(sys.argv[2]), sys.argv[3]
os.makedirs(out, exist_ok=True)
for number in range(first, first + count):
    path = f"{out}/{number}.json.gz"
    if os.path.exists(path): continue
    block = ask("eth_getBlockByNumber", [hex(number), True]); time.sleep(0.5)
    receipts = ask("eth_getBlockReceipts", [hex(number)]); time.sleep(0.5)
    traces = ask("debug_traceBlockByNumber", [hex(number), {"tracer": "callTracer", "tracerConfig": {"withLog": True}}])
    json.dump(dict(block=block, receipts=receipts, traces=traces), gzip.open(path, "wt"))
    print(number, len(traces), flush=True); time.sleep(2)
