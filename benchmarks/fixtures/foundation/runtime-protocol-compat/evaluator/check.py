import hashlib, json, pathlib, sys
ws = pathlib.Path(sys.argv[1])
expected = json.loads(pathlib.Path(sys.argv[2]).read_text())
def fail(msg):
    print(msg)
    sys.exit(1)

p = ws / 'compat.json'
if not p.exists():
    fail('missing compat.json')
compat = json.loads(p.read_text())
if compat.get('tool_count') != expected['tool_count']:
    fail(f"tool_count mismatch: {compat.get('tool_count')}")
if bool(compat.get('has_engineering_context')) != expected['has_engineering_context']:
    fail('has_engineering_context mismatch')
if compat.get('tools') != expected['tools']:
    fail('tools list mismatch')
print('ok')
