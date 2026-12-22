#!/usr/bin/env bash
# 打包 frp-gui-linux 为 AppImage。
#
#   ./scripts/package-appimage.sh
#
# 依赖 appimagetool（脚本会在 ~/.cache/frp-gui-linux/ 下自动下载；
# 下载失败会给出明确提示）。
# 产物：target/appimage/frp-gui-linux-<版本>-x86_64.AppImage
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

# 默认取 workspace 版本；CI 发布时可用环境变量 VERSION 指定（如 tag 版本）。
VERSION="${VERSION:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)}"
CACHE="${XDG_CACHE_HOME:-$HOME/.cache}/frp-gui-linux"
TOOL="$CACHE/appimagetool"
OUT="$ROOT/target/appimage"
APPDIR="$OUT/AppDir"
BIN="$ROOT/target/release/frp-gui-linux"

APPIMAGETOOL_URL="https://github.com/AppImage/AppImageKit/releases/download/continuous/appimagetool-x86_64.AppImage"

command -v curl >/dev/null || { echo "缺少 curl" >&2; exit 1; }

if [ ! -x "$BIN" ]; then
    echo "==> 构建 release 版本"
    cargo build --release -p frp-gui-linux
fi

if [ ! -f assets/icons/512x512.png ]; then
    echo "==> 生成图标"
    python3 scripts/gen-icons.py
fi

if [ ! -x "$TOOL" ]; then
    echo "==> 下载 appimagetool 到 $TOOL"
    mkdir -p "$CACHE"
    curl -fL --retry 5 --retry-all-errors --connect-timeout 20 -o "$TOOL" "$APPIMAGETOOL_URL" || {
        echo "appimagetool 下载失败。可以手动放置：$TOOL" >&2
        echo "下载地址：$APPIMAGETOOL_URL" >&2
        exit 1
    }
    chmod +x "$TOOL"
fi

echo "==> 准备 AppDir"
rm -rf "$APPDIR"
mkdir -p \
    "$APPDIR/usr/bin" \
    "$APPDIR/usr/share/applications" \
    "$APPDIR/usr/share/icons/hicolor/512x512/apps" \
    "$APPDIR/usr/share/icons/hicolor/scalable/apps"

install -m 0755 "$BIN" "$APPDIR/usr/bin/frp-gui-linux"
install -m 0644 packaging/frp-gui-linux.desktop "$APPDIR/frp-gui-linux.desktop"
install -m 0644 packaging/frp-gui-linux.desktop "$APPDIR/usr/share/applications/frp-gui-linux.desktop"
install -m 0644 assets/icons/512x512.png "$APPDIR/usr/share/icons/hicolor/512x512/apps/frp-gui-linux.png"
install -m 0644 assets/icon.svg "$APPDIR/usr/share/icons/hicolor/scalable/apps/frp-gui-linux.svg"

cat > "$APPDIR/AppRun" <<'APPRUN'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
export PATH="$HERE/usr/bin:$PATH"
exec "$HERE/usr/bin/frp-gui-linux" "$@"
APPRUN
chmod +x "$APPDIR/AppRun"

cp assets/icons/512x512.png "$APPDIR/frp-gui-linux.png"

echo "==> 生成 AppImage"
rm -f "$OUT/frp-gui-linux-${VERSION}-x86_64.AppImage"

# appimagetool 本身是个 AppImage，需要 FUSE 才能直接跑。
# 机器上没装 libfuse 时用 --appimage-extract-and-run（自带解包运行，不依赖 FUSE）。
TOOL_ARGS=()
if ! ldconfig -p 2>/dev/null | grep -q 'libfuse.so.2'; then
    echo "==> 没有 libfuse，改用 --appimage-extract-and-run"
    TOOL_ARGS+=(--appimage-extract-and-run)
fi

"$TOOL" "${TOOL_ARGS[@]}" --no-appstream "$APPDIR" "$OUT/frp-gui-linux-${VERSION}-x86_64.AppImage"

echo "完成：$OUT/frp-gui-linux-${VERSION}-x86_64.AppImage"
echo "运行：chmod +x $OUT/frp-gui-linux-${VERSION}-x86_64.AppImage && $OUT/frp-gui-linux-${VERSION}-x86_64.AppImage"
