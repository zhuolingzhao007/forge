import hashlib, json, pathlib, sys
ws = pathlib.Path(sys.argv[1])
expected = json.loads(pathlib.Path(sys.argv[2]).read_text())
def fail(msg):
    print(msg)
    sys.exit(1)

p = ws / 'context.json'
if not p.exists():
    fail('missing context.json')
ctx = json.loads(p.read_text())
if ctx.get('symbol') != expected['symbol']:
    fail(f"symbol mismatch: {ctx.get('symbol')}")
for key in ['consumers', 'tests']:
    got = ctx.get(key)
    if sorted(got or []) != sorted(expected[key]):
        fail(f'{key} mismatch: {got} != {expected[key]}')
print('ok')
