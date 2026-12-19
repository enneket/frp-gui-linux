#!/usr/bin/env bash
# 开发入口：自动带上链接垫片后转交 cargo。
#
#   ./scripts/dev.sh build
#   ./scripts/dev.sh test --workspace
#   ./scripts/dev.sh run -p frp-gui-linux -- --snap /tmp/x.png
#
# 若系统已装 libxkbcommon-dev / libwayland-dev（见 scripts/bootstrap.sh），
# 垫片脚本会自动检测并跳过。
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

# shellcheck source=/dev/null
source scripts/link-shim.sh >/dev/null

if [ "$#" -eq 0 ]; then
  set -- build
fi
exec cargo "$@"
