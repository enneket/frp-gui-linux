#!/usr/bin/env bash
# 链接垫片：当系统缺少 libxkbcommon-dev / libwayland-dev（只有 .so.0 运行时）时，
# 在临时目录里造出 .so 开发符号链接，让 rustc/ld 能完成链接。
#
#   source scripts/link-shim.sh
#   cargo build -p frp-gui-linux
#
# 说明：
#  - 垫片只放在临时目录，不修改系统任何文件；
#  - 产物运行时仍依赖系统原有的 libxkbcommon.so.0 / libwayland-client.so.0，行为一致；
#  - 正规做法仍是 `sudo ./scripts/bootstrap.sh` 装上 dev 包，届时无需本垫片。
set -euo pipefail

SHIM_DIR="${FRP_GUI_LINUX_LINK_SHIM:-/tmp/frp-gui-linux-link-shim}"
LIBDIR="/usr/lib/x86_64-linux-gnu"

mkdir -p "$SHIM_DIR"
linked=0
for base in libxkbcommon libwayland-client libwayland-cursor libwayland-egl; do
  if [ -e "$LIBDIR/$base.so" ]; then
    continue
  fi
  if [ -e "$LIBDIR/$base.so.0" ]; then
    ln -sf "$LIBDIR/$base.so.0" "$SHIM_DIR/$base.so"
    linked=$((linked + 1))
  fi
done

if [ "$linked" -eq 0 ]; then
  echo "系统已具备全部开发符号链接，无需垫片。"
else
  echo "已在 $SHIM_DIR 造出 $linked 个链接符号链接。"
  export RUSTFLAGS="${RUSTFLAGS:-} -L native=$SHIM_DIR"
  echo "RUSTFLAGS=$RUSTFLAGS"
fi
