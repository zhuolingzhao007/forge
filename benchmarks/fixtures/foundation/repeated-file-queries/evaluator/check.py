import hashlib, json, pathlib, sys
ws = pathlib.Path(sys.argv[1])
expected = json.loads(pathlib.Path(sys.argv[2]).read_text())
def fail(msg):
    print(msg)
    sys.exit(1)

p = ws / 'result.txt'
if not p.exists():
    fail('missing result.txt')
if p.read_text().strip() != expected['result']:
    fail(f'result mismatch: {p.read_text()!r}')
print('ok')
