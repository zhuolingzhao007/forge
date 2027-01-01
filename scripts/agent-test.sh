#!/usr/bin/env bash
# Agent / team-run 测试入口（由 project-setup 生成）：按提交状态 + 命令哈希复用成功结果，并做全局排队。
# 用法：
#   scripts/agent-test.sh [--force] run <scope> [额外参数...]
#   scripts/agent-test.sh affected [base-ref]     # 按 scripts/agent-test.conf 的 @ 规则给出建议
#   scripts/agent-test.sh list
# 配置：scripts/agent-test.conf（每行 `scope|命令`；affected 规则 `@路径glob|scope|附加参数`），AGENT_TEST_CONF 可覆盖。
# --force / --no-cache：忽略成功缓存，亲自重跑（verifier 关键结论、收尾全量使用）。
set -uo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
CONF="${AGENT_TEST_CONF:-$ROOT/scripts/agent-test.conf}"
NAME=$(basename "$ROOT" | tr -cd 'A-Za-z0-9_.-')
CACHE_DIR="${AGENT_TEST_CACHE_DIR:-/tmp/${NAME}-agent-test-cache}"
COMMON=$(git -C "$ROOT" rev-parse --path-format=absolute --git-common-dir 2>/dev/null || printf '%s' "${TMPDIR:-/tmp}")
LOCK="${AGENT_TEST_LOCK:-${COMMON}/forge-agent-test.lock}"
WAIT="${AGENT_TEST_LOCK_WAIT:-900}"
FORCE=0
while [ "${1:-}" = "--force" ] || [ "${1:-}" = "--no-cache" ]; do FORCE=1; shift; done
[ $# -gt 0 ] || { sed -n '2,10p' "$0"; exit 2; }
SUBCMD=$1; shift
[ -f "$CONF" ] || { printf '找不到配置：%s；请恢复 scripts/agent-test.conf，或用 AGENT_TEST_CONF 指定配置文件。\n' "$CONF" >&2; exit 2; }
conf_lines() { grep -v '^[[:space:]]*#' "$CONF" | grep -v '^[[:space:]]*$' || true; }
scope_cmd() {
  conf_lines | while IFS='|' read -r k cmd rest; do
    [ "$k" = "$1" ] && { printf '%s' "$cmd"; break; }
  done
}
state_key() {
  local common repo_key state
  common=$(git -C "$ROOT" rev-parse --path-format=absolute --git-common-dir 2>/dev/null || echo "$ROOT")
  repo_key=$(printf '%s' "$common" | git hash-object --stdin 2>/dev/null || echo "norepo")
  state=$(cd "$ROOT" && {
    printf 'CMD:%s\n' "$*"
    git rev-parse HEAD 2>/dev/null || true
    git diff HEAD --binary 2>/dev/null || true
    while IFS= read -r -d '' f; do
      printf '%s\n' "$f"
      git hash-object -- "$f" 2>/dev/null || true
    done < <(git ls-files --others --exclude-standard -z 2>/dev/null)
  } | git hash-object --stdin 2>/dev/null || echo "nostate")
  printf '%s-%s' "$repo_key" "$state"
}
acquire_lock() {
  [ "${AGENT_TEST_NO_LOCK:-}" = "1" ] && return 0
  _waited=0
  if ! mkdir "$LOCK" 2>/dev/null; then
    echo "等待 agent-test 锁（另一个测试/构建占用中，最长 ${WAIT}s）..." >&2
    while ! mkdir "$LOCK" 2>/dev/null; do
      _owner=$(cat "$LOCK/pid" 2>/dev/null || true)
      if [ -n "$(find "$LOCK" -maxdepth 0 -mmin +30 2>/dev/null)" ] && { [ -z "$_owner" ] || ! kill -0 "$_owner" 2>/dev/null; }; then
        echo "回收陈锁：$LOCK" >&2
        rm -rf "$LOCK"
        continue
      fi
      sleep 1
      _waited=$((_waited + 1))
      if [ "$_waited" -ge "$WAIT" ]; then
        echo "等待 agent-test 锁超时（${_waited}s）；请稍后重试，或把命令放后台等待通知。" >&2
        return 1
      fi
    done
  fi
  echo "$$" > "$LOCK/pid" 2>/dev/null || true
  trap 'rm -rf "$LOCK"' EXIT INT TERM
  return 0
}

case "$SUBCMD" in
  list)
    conf_lines | while IFS='|' read -r k cmd rest; do
      if [[ "$k" != @* ]]; then
        echo "$k: $cmd"
      fi
    done
    ;;
  run)
    [ $# -gt 0 ] || { sed -n '2,10p' "$0"; exit 2; }
    scope=$1; shift
    cmd=$(scope_cmd "$scope")
    [ -n "$cmd" ] || { echo "未配置 scope：${scope}（用 scripts/agent-test.sh list 查看）" >&2; exit 2; }
    cmdline="$cmd"
    for a in "$@"; do cmdline="$cmdline $(printf '%q' "$a")"; done
    mkdir -p "$CACHE_DIR" 2>/dev/null || true
    find "$CACHE_DIR" -type f -mtime +7 -delete 2>/dev/null || true
    key=$(state_key "$cmdline")
    cache_file="$CACHE_DIR/$key.log"
    if [ "$FORCE" = 0 ] && [ -f "$cache_file" ]; then
      echo "[agent-test] 命中成功缓存（同一提交状态 + 同一命令；需要重跑加 --force）：$cmdline"
      cat "$cache_file"
      exit 0
    fi
    acquire_lock || exit 2
    echo "[agent-test] 运行：$cmdline"
    # Rust/编译缓存：有 sccache 时自动启用（不影响非 Rust 命令；AGENT_TEST_NO_SCCACHE=1 关闭）。
    if [ "${AGENT_TEST_NO_SCCACHE:-}" != "1" ] && command -v sccache >/dev/null 2>&1; then
      export RUSTC_WRAPPER="${RUSTC_WRAPPER:-sccache}"
      export CARGO_INCREMENTAL=0
    fi
    start=$(date +%s)
    tmp_log=$(mktemp "${TMPDIR:-/tmp}/${NAME}-agent-test.XXXXXX")
    ( cd "$ROOT" && bash -c "$cmdline" ) 2>&1 | tee "$tmp_log"
    rc=${PIPESTATUS[0]}
    end=$(date +%s)
    if [ "$rc" = 0 ]; then
      {
        printf '# [agent-test] %s\n# cmd: %s\n# duration: %ss\n' "$(date '+%Y-%m-%d %H:%M:%S')" "$cmdline" "$((end - start))"
        cat "$tmp_log"
      } > "$cache_file" 2>/dev/null || true
    fi
    rm -f "$tmp_log"
    echo "[agent-test] 完成 rc=${rc}（$((end - start))s）"
    exit "$rc"
    ;;
  affected)
    base=${1:-HEAD}
    changed=$( { git -C "$ROOT" diff --name-only "$base" 2>/dev/null; git -C "$ROOT" ls-files --others --exclude-standard 2>/dev/null; } | sort -u )
    [ -n "$changed" ] || { echo "没有改动（base=${base}）"; exit 0; }
    hits=$(
      conf_lines | while IFS='|' read -r pat scope extra; do
        [ "${pat#@}" = "$pat" ] && continue
        pat=${pat#@}
        for f in $changed; do
          [ -z "$f" ] && continue
          # shellcheck disable=SC2053
          if [[ "$f" == $pat ]]; then printf '%s|%s\n' "${scope}" "${extra}"; fi
        done
      done | sort -u
    )
    if [ -n "$hits" ]; then
      echo "# 受影响测试建议（base=${base}；配置：${CONF}）："
      echo "$hits" | while IFS='|' read -r scope extra; do
        echo "scripts/agent-test.sh run ${scope}${extra:+ $extra}"
      done
    else
      echo "# 没有匹配到 affected 规则（base=${base}）；可运行 scripts/agent-test.sh list 查看可用 scope，保守跑相关全部 scope"
    fi
    ;;
  *)
    sed -n '2,10p' "$0"; exit 2 ;;
esac
