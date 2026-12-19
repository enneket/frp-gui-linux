#!/usr/bin/env bash
# 安装构建 Rune GUI 所需的系统依赖。
#
#   sudo ./scripts/bootstrap.sh
#
# 说明：
#  - pkg-config / libxkbcommon-dev / libwayland-dev 是 Rune 在 Linux 上的硬性链接依赖
#    （Rune README 的 "Linux system packages" 一节明确要求）。
#  - cmake / clang 为可选项：仅当 wgpu/naga 编译报缺工具链时才需要。
#  - 本脚本只装包，不改任何项目文件。
set -euo pipefail

APT_PACKAGES=(
  pkg-config
  libxkbcommon-dev
  libwayland-dev
  libxkbcommon-x11-0
  mesa-vulkan-drivers
)
OPTIONAL_PACKAGES=(cmake clang)

if ! command -v apt-get >/dev/null 2>&1; then
  echo "未找到 apt-get，本脚本仅适用于 Debian/Ubuntu 系。" >&2
  exit 1
fi

echo "==> 安装: ${APT_PACKAGES[*]}"
apt-get update
apt-get install -y "${APT_PACKAGES[@]}"

if [[ "${1:-}" == "--with-build-tools" ]]; then
  echo "==> 安装可选构建工具: ${OPTIONAL_PACKAGES[*]}"
  apt-get install -y "${OPTIONAL_PACKAGES[@]}"
fi

echo "==> 校验"
command -v pkg-config >/dev/null && echo "  pkg-config: $(pkg-config --version)" || {
  echo "  pkg-config 缺失" >&2
  exit 1
}
pkg-config --exists wayland-client && echo "  wayland-client: OK" || echo "  wayland-client: 缺失 (libwayland-dev 未装好)"
pkg-config --exists xkbcommon && echo "  xkbcommon: OK" || echo "  xkbcommon: 缺失 (libxkbcommon-dev 未装好)"

cat <<'EOF'

完成。接下来：
  cargo build --workspace
  cargo test  --workspace
  cargo run -p frp-gui-linux -- --snap /tmp/shot.png      # 无头渲染自检
EOF
