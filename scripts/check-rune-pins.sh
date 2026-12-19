#!/usr/bin/env bash
# 校验本仓库的 Rune pin 与 [patch.crates-io] 列表是否与 pinned rev 一致。
#
# Rune 的 README 明确要求：所有 Rune 依赖与 patch 必须使用同一个 (git URL, rev)，
# 否则 Cargo 会构建两份 Rune，或提示 "Patch ... was not used in the crate graph"。
# 本脚本把上游 pinned rev 的根 Cargo.toml 拉下来，逐项比对。
#
#   ./scripts/check-rune-pins.sh
#
# 退出码 0 = 一致；非 0 = 不一致。
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
REV="$(tr -d '[:space:]' < "$ROOT/RUNE_REV")"
URL="https://github.com/anomalyco/rune"
CACHE="${XDG_CACHE_HOME:-$HOME/.cache}/frp-gui-linux/rune-src"

if [[ -z "$REV" ]]; then
  echo "RUNE_REV 为空" >&2
  exit 1
fi

echo "pinned rev: $REV"

# 1) 取上游 pinned rev 的根 Cargo.toml
mkdir -p "$(dirname "$CACHE")"
if [[ ! -d "$CACHE/.git" ]]; then
  echo "==> 克隆 Rune 源码（blobless）到 $CACHE"
  rm -rf "$CACHE"
  git clone --filter=blob:none --no-checkout --quiet "$URL" "$CACHE"
fi
if ! git -C "$CACHE" cat-file -e "$REV^{commit}" 2>/dev/null; then
  echo "==> 拉取 $REV"
  git -C "$CACHE" fetch --quiet origin "$REV" || {
    echo "无法获取 rev $REV" >&2
    exit 1
  }
fi
git -C "$CACHE" show "$REV:Cargo.toml" > /tmp/rune-Cargo.toml

# 2) 上游 patch 列表
upstream="$(awk '/^\[patch.crates-io\]/{f=1;next} /^\[/{f=0} f && /^[a-zA-Z0-9_-]+ =/{print $1}' /tmp/rune-Cargo.toml | sort -u)"
# 3) 本仓库 patch 列表
ours="$(awk '/^\[patch.crates-io\]/{f=1;next} /^\[/{f=0} f && /^[a-zA-Z0-9_-]+ =/{print $1}' "$ROOT/Cargo.toml" | sort -u)"

status=0
missing="$(comm -23 <(echo "$upstream") <(echo "$ours"))"
extra="$(comm -13 <(echo "$upstream") <(echo "$ours"))"

if [[ -n "$missing" ]]; then
  echo "缺少 patch 条目: $(echo "$missing" | tr '\n' ' ')" >&2
  status=1
fi
if [[ -n "$extra" ]]; then
  echo "多余的 patch 条目: $(echo "$extra" | tr '\n' ' ')" >&2
  status=1
fi

# 4) 所有 Rune 相关行必须用同一个 rev
bad_rev="$(grep -nE 'anomalyco/rune' "$ROOT/Cargo.toml" | grep -v "$REV" || true)"
if [[ -n "$bad_rev" ]]; then
  echo "以下行的 rev 与 RUNE_REV 不一致:" >&2
  echo "$bad_rev" >&2
  status=1
fi

if [[ $status -eq 0 ]]; then
  echo "OK: patch 列表与上游 $REV 一致（$(echo "$upstream" | wc -l) 项）"
else
  echo "pin 校验失败" >&2
fi
exit $status
