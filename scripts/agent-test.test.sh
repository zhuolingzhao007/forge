#!/usr/bin/env bash
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
task_tmp=$(mktemp -d "${TMPDIR:-/tmp}/forge-agent-test.XXXXXX")
trap 'rm -rf "$task_tmp"' EXIT
fixture="$task_tmp/repo"
mkdir -p "$fixture/scripts"
cp "$ROOT/scripts/agent-test.sh" "$ROOT/scripts/agent-test.conf" "$fixture/scripts/"
export AGENT_TEST_CACHE_DIR="$task_tmp/cache" AGENT_TEST_LOCK="$task_tmp/lock" AGENT_TEST_NO_SCCACHE=1
unset AGENT_TEST_CONF
entry="$fixture/scripts/agent-test.sh"

check_status() {
  local expected=$1 actual
  shift
  actual=0
  output=$("$@" 2>&1) || actual=$?
  if [ "$actual" -ne "$expected" ]; then
    printf 'Expected exit %s, got %s: %s\n%s\n' "$expected" "$actual" "$*" "$output" >&2
    exit 1
  fi
}

check_status 0 "$entry" list
for scope in arch rust ui runtime full scripts; do
  [[ "$output" == *"$scope: "* ]]
done
[[ "$output" != *'@crates/'* ]]

git -C "$fixture" init -q
git -C "$fixture" add scripts
git -C "$fixture" -c user.name=Fixture -c user.email=fixture@example.invalid commit -qm fixture
mkdir -p "$fixture/runtime/pi" "$fixture/crates/forge-protocol"
touch "$fixture/runtime/pi/change.ts" "$fixture/crates/forge-protocol/change.rs"
check_status 0 "$entry" affected HEAD
for scope in rust runtime; do
  [[ "$output" == *"scripts/agent-test.sh run $scope"* ]]
done
[[ "$output" != *'run ui'* ]]
rm -rf "$fixture/runtime" "$fixture/crates"
touch "$fixture/scripts/agent-test-extra"
check_status 0 "$entry" affected HEAD
[[ "$output" == *'scripts/agent-test.sh run scripts'* ]]
[[ "$output" != *'run rust'* && "$output" != *'run runtime'* ]]

check_status 2 env AGENT_TEST_CONF="$task_tmp/missing.conf" "$entry" list
[[ "$output" == *"$task_tmp/missing.conf"* && "$output" == *'AGENT_TEST_CONF'* ]]
[[ "$output" != *'unbound variable'* ]]
check_status 2 "$entry" run missing
[[ "$output" == *'missing'* && "$output" != *'unbound variable'* ]]

for order in first last; do
  if [ "$order" = first ]; then
    printf '@scripts/*|ok\nok|printf "argument=<%%s>\\n"\n' > "$task_tmp/override.conf"
  else
    printf 'ok|printf "argument=<%%s>\\n"\n@scripts/*|ok\n' > "$task_tmp/override.conf"
  fi
  check_status 0 env AGENT_TEST_CONF="$task_tmp/override.conf" "$entry" list
  [[ "$output" == 'ok: '* && "$output" != *'@scripts/'* ]]
  check_status 0 env AGENT_TEST_CONF="$task_tmp/override.conf" "$entry" affected HEAD
  [[ "$output" == *'scripts/agent-test.sh run ok'* ]]
done
check_status 0 env AGENT_TEST_CONF="$task_tmp/override.conf" "$entry" --force run ok 'two words'
[[ "$output" == *'argument=<two words>'* ]]
[[ ! -e "$AGENT_TEST_LOCK" ]]
check_status 0 env AGENT_TEST_CONF="$task_tmp/override.conf" "$entry" run ok 'two words'
[[ "$output" == *'命中成功缓存'* ]]
check_status 0 env AGENT_TEST_CONF="$task_tmp/override.conf" "$entry" --force run ok 'two words'
[[ "$output" != *'命中成功缓存'* && "$output" == *'argument=<two words>'* ]]
printf 'fail|exit 7\n' > "$task_tmp/override.conf"
check_status 7 env AGENT_TEST_CONF="$task_tmp/override.conf" "$entry" run fail
[[ ! -e "$AGENT_TEST_LOCK" ]]

git -C "$fixture" worktree add --quiet --detach "$task_tmp/worktree" HEAD
shared_lock="$fixture/.git/forge-agent-test.lock"
parallel_entry="$task_tmp/worktree/scripts/agent-test.sh"
printf 'ok|printf "shared lock command ran\\n"\n' > "$task_tmp/override.conf"
mkdir "$shared_lock"
printf '2147483647\n' > "$shared_lock/pid"
touch -t 200001010000 "$shared_lock"
check_status 0 env -u AGENT_TEST_LOCK AGENT_TEST_CONF="$task_tmp/override.conf" "$parallel_entry" --force run ok
[[ "$output" == *'回收陈锁'* && "$output" == *'shared lock command ran'* ]]
[[ ! -e "$shared_lock" ]]
printf 'agent-test checks passed\n'
