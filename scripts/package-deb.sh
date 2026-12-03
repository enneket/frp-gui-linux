#!/usr/bin/env bash
# 打包 frp-gui 为 Debian 包（.deb）。
#
#   ./scripts/package-deb.sh
#
# 产物：target/deb/frp-gui_<版本>_<架构>.deb
# 安装：sudo dpkg -i target/deb/frp-gui_*.deb
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
ARCH="$(dpkg --print-architecture)"
OUT="$ROOT/target/deb"
STAGE="$OUT/frp-gui_${VERSION}_${ARCH}"
BIN="$ROOT/target/release/frp-gui"

command -v dpkg-deb >/dev/null || { echo "缺少 dpkg-deb，请先安装 dpkg" >&2; exit 1; }

if [ ! -x "$BIN" ]; then
    echo "==> 构建 release 版本"
    cargo build --release -p frp-gui
fi

if [ ! -f assets/icons/512x512.png ]; then
    echo "==> 生成图标"
    python3 scripts/gen-icons.py
fi

echo "==> 准备打包目录 $STAGE"
rm -rf "$STAGE"
mkdir -p \
    "$STAGE/DEBIAN" \
    "$STAGE/usr/bin" \
    "$STAGE/usr/share/applications" \
    "$STAGE/usr/share/icons/hicolor/512x512/apps" \
    "$STAGE/usr/share/icons/hicolor/scalable/apps" \
    "$STAGE/usr/share/doc/frp-gui"

install -m 0755 "$BIN" "$STAGE/usr/bin/frp-gui"
install -m 0644 packaging/frp-gui.desktop "$STAGE/usr/share/applications/frp-gui.desktop"
install -m 0644 assets/icons/512x512.png "$STAGE/usr/share/icons/hicolor/512x512/apps/frp-gui.png"
install -m 0644 assets/icon.svg "$STAGE/usr/share/icons/hicolor/scalable/apps/frp-gui.svg"
if [ -f README.md ]; then
    install -m 0644 README.md "$STAGE/usr/share/doc/frp-gui/README.md"
fi

sed -e "s/{{VERSION}}/$VERSION/" -e "s/{{ARCH}}/$ARCH/" \
    packaging/deb/control.in > "$STAGE/DEBIAN/control"
install -m 0755 packaging/deb/postinst "$STAGE/DEBIAN/postinst"
install -m 0755 packaging/deb/prerm "$STAGE/DEBIAN/prerm"

echo "==> 生成 deb"
dpkg-deb --root-owner-group --build "$STAGE" "$OUT/frp-gui_${VERSION}_${ARCH}.deb"

echo "==> 校验"
dpkg-deb --info "$OUT/frp-gui_${VERSION}_${ARCH}.deb" | sed -n '1,12p'
dpkg-deb --contents "$OUT/frp-gui_${VERSION}_${ARCH}.deb" | sed -n '1,20p'
echo
echo "完成：$OUT/frp-gui_${VERSION}_${ARCH}.deb"
echo "安装：sudo dpkg -i $OUT/frp-gui_${VERSION}_${ARCH}.deb"
