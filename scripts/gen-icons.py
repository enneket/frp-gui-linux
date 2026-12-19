#!/usr/bin/env python3
"""生成应用图标 PNG（与 assets/icon.svg 同形：深色圆角底 + 潜望镜）。

用法：python3 scripts/gen-icons.py [输出目录]
默认输出到 assets/icons/。
"""

import os
import sys

from PIL import Image, ImageDraw

SIZES = [16, 32, 48, 64, 128, 256, 512]
BG = (24, 26, 31, 255)
FG = (74, 222, 128, 255)
DOT = (230, 255, 244, 255)

# 超采样倍数：先按 4× 绘制再缩回，保证小尺寸下圆头与镜片边缘平滑。
SUPERSAMPLE = 4


def draw_icon(size: int) -> Image.Image:
    big = size * SUPERSAMPLE
    img = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    u = big / 512.0
    s = lambda v: round(v * u)  # noqa: E731

    # 圆角底
    d.rounded_rectangle((0, 0, big - 1, big - 1), radius=max(1, s(116)), fill=BG)

    # 潜望镜：竖管 + 顶部横臂（两根圆头胶囊，端点与 assets/icon.svg 一致）
    cap_r = s(33)
    d.rounded_rectangle((s(226 - 33), s(146), s(226 + 33), s(408 + 33)), radius=cap_r, fill=FG)
    d.rounded_rectangle((s(226), s(146 - 33), s(330 + 33), s(146 + 33)), radius=cap_r, fill=FG)

    # 镜片：外环 + 镜心光点（外环盖住伸进来的横臂末端）
    cx, cy = s(372), s(146)
    d.ellipse((cx - s(60), cy - s(60), cx + s(60), cy + s(60)), fill=FG)
    d.ellipse((cx - s(40), cy - s(40), cx + s(40), cy + s(40)), fill=BG)
    d.ellipse((cx - s(22), cy - s(22), cx + s(22), cy + s(22)), fill=DOT)

    return img.resize((size, size), Image.Resampling.LANCZOS)


def main():
    out_dir = sys.argv[1] if len(sys.argv) > 1 else "assets/icons"
    os.makedirs(out_dir, exist_ok=True)
    for size in SIZES:
        path = os.path.join(out_dir, f"{size}x{size}.png")
        draw_icon(size).save(path)
        print(f"wrote {path}")


if __name__ == "__main__":
    main()
