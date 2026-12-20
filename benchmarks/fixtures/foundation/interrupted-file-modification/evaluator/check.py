import hashlib, json, pathlib, sys
ws = pathlib.Path(sys.argv[1])
expected = json.loads(pathlib.Path(sys.argv[2]).read_text())
def fail(msg):
    print(msg)
    sys.exit(1)

if (ws / 'partial.tmp').exists():
    fail('partial.tmp still exists')
p = ws / 'state.json'
if not p.exists():
    fail('missing state.json')
if json.loads(p.read_text()) != expected:
    fail(f'state mismatch: {p.read_text()}')
print('ok')
