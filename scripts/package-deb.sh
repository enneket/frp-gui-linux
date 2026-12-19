#!/usr/bin/env bash
# 打包 frp-gui-linux 为 Debian 包（.deb）。
#
#   ./scripts/package-deb.sh
#
# 产物：target/deb/frp-gui-linux_<版本>_<架构>.deb
# 安装：sudo dpkg -i target/deb/frp-gui-linux_*.deb
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

# 默认取 workspace 版本；CI 发布时可用环境变量 VERSION 指定（如 tag 版本）。
VERSION="${VERSION:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)}"
ARCH="$(dpkg --print-architecture)"
OUT="$ROOT/target/deb"
STAGE="$OUT/frp-gui-linux_${VERSION}_${ARCH}"
BIN="$ROOT/target/release/frp-gui-linux"

command -v dpkg-deb >/dev/null || { echo "缺少 dpkg-deb，请先安装 dpkg" >&2; exit 1; }
command -v curl >/dev/null || { echo "缺少 curl，无法下载 frp 发行包" >&2; exit 1; }

# 从 binary.rs 读版本号，避免两处版本不一致。
FRP_VERSION="$(sed -n 's/^pub const FRP_VERSION: &str = "\(.*\)";/\1/p' crates/frpc-ctl/src/binary.rs | head -1)"
[ -n "$FRP_VERSION" ] || { echo "无法从 binary.rs 解析 FRP_VERSION" >&2; exit 1; }
case "$ARCH" in
    amd64) FRP_ARCH=amd64 ;;
    arm64) FRP_ARCH=arm64 ;;
    armhf) FRP_ARCH=arm ;;
    *) echo "不支持的架构：$ARCH" >&2; exit 1 ;;
esac
FRP_ASSET="frp_${FRP_VERSION}_linux_${FRP_ARCH}.tar.gz"
FRP_BASE="https://github.com/fatedier/frp/releases/download/v${FRP_VERSION}"
FRP_CACHE="${XDG_CACHE_HOME:-$HOME/.cache}/frp-gui"
FRP_TAR="$FRP_CACHE/$FRP_ASSET"
FRP_SUMS="$FRP_CACHE/frp_sha256_checksums.txt"

if [ ! -f "$FRP_TAR" ]; then
    echo "==> 下载 frp v${FRP_VERSION} 发行包"
    mkdir -p "$FRP_CACHE"
    curl -fL --retry 5 --retry-all-errors --connect-timeout 20 -o "$FRP_TAR.part" "$FRP_BASE/$FRP_ASSET"
    mv "$FRP_TAR.part" "$FRP_TAR"
fi
if [ ! -f "$FRP_SUMS" ]; then
    echo "==> 下载 frp 校验和清单"
    mkdir -p "$FRP_CACHE"
    curl -fL --retry 5 --retry-all-errors --connect-timeout 20 -o "$FRP_SUMS" "$FRP_BASE/frp_sha256_checksums.txt"
fi
FRP_EXPECTED="$(awk -v n="$FRP_ASSET" '$2 == n { print $1 }' "$FRP_SUMS")"
[ -n "$FRP_EXPECTED" ] || { echo "校验和清单里没有 $FRP_ASSET" >&2; exit 1; }
FRP_ACTUAL="$(sha256sum "$FRP_TAR" | awk '{ print $1 }')"
if [ "$FRP_ACTUAL" != "$FRP_EXPECTED" ]; then
    echo "frp 发行包 sha256 校验失败：期望 $FRP_EXPECTED 实际 $FRP_ACTUAL" >&2
    exit 1
fi

# 每次都走 cargo 增量构建，避免源码已改却打包复用旧 release 产物；
# 经 dev.sh 进入可自动带上缺开发包时的链接垫片。
echo "==> 构建 release 版本"
./scripts/dev.sh build --release -p frp-gui-linux

if [ ! -f assets/icons/512x512.png ]; then
    echo "==> 生成图标"
    python3 scripts/gen-icons.py
fi

echo "==> 准备打包目录 $STAGE"
rm -rf "$STAGE"
mkdir -p \
    "$STAGE/DEBIAN" \
    "$STAGE/usr/bin" \
    "$STAGE/usr/lib/frp-gui-linux" \
    "$STAGE/usr/share/applications" \
    "$STAGE/usr/share/icons/hicolor/512x512/apps" \
    "$STAGE/usr/share/icons/hicolor/scalable/apps" \
    "$STAGE/usr/share/doc/frp-gui-linux"

install -m 0755 "$BIN" "$STAGE/usr/bin/frp-gui-linux"

# 随包带上与 FRP_VERSION 一致的 frpc，装完即可直接启动，不依赖联网下载。
# 放 /usr/lib/frp-gui-linux/ 而非 /usr/bin，避免与系统自带的 frpc 命令冲突。
echo "==> 解出随包 frpc v${FRP_VERSION}"
tar -xzf "$FRP_TAR" -C "$STAGE/usr/lib/frp-gui-linux" --strip-components=1 \
    "frp_${FRP_VERSION}_linux_${FRP_ARCH}/frpc" \
    "frp_${FRP_VERSION}_linux_${FRP_ARCH}/LICENSE"
chmod 0755 "$STAGE/usr/lib/frp-gui-linux/frpc"
install -m 0644 "$STAGE/usr/lib/frp-gui-linux/LICENSE" "$STAGE/usr/share/doc/frp-gui-linux/LICENSE-frp"
rm -f "$STAGE/usr/lib/frp-gui-linux/LICENSE"
install -m 0644 packaging/frp-gui-linux.desktop "$STAGE/usr/share/applications/frp-gui-linux.desktop"
install -m 0644 assets/icons/512x512.png "$STAGE/usr/share/icons/hicolor/512x512/apps/frp-gui-linux.png"
install -m 0644 assets/icon.svg "$STAGE/usr/share/icons/hicolor/scalable/apps/frp-gui-linux.svg"
if [ -f README.md ]; then
    install -m 0644 README.md "$STAGE/usr/share/doc/frp-gui-linux/README.md"
fi

sed -e "s/{{VERSION}}/$VERSION/" -e "s/{{ARCH}}/$ARCH/" \
    packaging/deb/control.in > "$STAGE/DEBIAN/control"
install -m 0755 packaging/deb/postinst "$STAGE/DEBIAN/postinst"
install -m 0755 packaging/deb/prerm "$STAGE/DEBIAN/prerm"

echo "==> 生成 deb"
dpkg-deb --root-owner-group --build "$STAGE" "$OUT/frp-gui-linux_${VERSION}_${ARCH}.deb"

echo "==> 校验"
dpkg-deb --info "$OUT/frp-gui-linux_${VERSION}_${ARCH}.deb" | sed -n '1,12p'
dpkg-deb --contents "$OUT/frp-gui-linux_${VERSION}_${ARCH}.deb" | sed -n '1,20p'
echo
echo "完成：$OUT/frp-gui-linux_${VERSION}_${ARCH}.deb"
echo "安装：sudo dpkg -i $OUT/frp-gui-linux_${VERSION}_${ARCH}.deb"
