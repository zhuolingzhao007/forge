import hashlib, json, pathlib, sys
ws = pathlib.Path(sys.argv[1])
expected = json.loads(pathlib.Path(sys.argv[2]).read_text())
def fail(msg):
    print(msg)
    sys.exit(1)

summary_path = ws / 'summary.json'
if not summary_path.exists():
    fail('missing summary.json')
try:
    summary = json.loads(summary_path.read_text())
except Exception as e:
    fail(f'invalid summary.json: {e}')
if summary.get('count') != expected['count']:
    fail(f"count mismatch: {summary.get('count')} != {expected['count']}")
if summary.get('first_name') != expected['first_name']:
    fail(f"first_name mismatch: {summary.get('first_name')} != {expected['first_name']}")
data_path = ws / 'baye_data.json'
if hashlib.sha256(data_path.read_bytes()).hexdigest() != expected['source_sha256']:
    fail('source baye_data.json was modified')
print('ok')
