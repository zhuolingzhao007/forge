import hashlib, json, pathlib, sys
ws = pathlib.Path(sys.argv[1])
expected = json.loads(pathlib.Path(sys.argv[2]).read_text())
def fail(msg):
    print(msg)
    sys.exit(1)

for rel, want in expected.items():
    p = ws / rel
    if not p.exists():
        fail(f'missing {rel}')
    if p.read_text().strip() != want:
        fail(f'{rel} mismatch: {p.read_text()!r} != {want!r}')
print('ok')
