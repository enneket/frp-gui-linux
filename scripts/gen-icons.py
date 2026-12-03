#!/usr/bin/env python3
"""生成应用图标 PNG（与 assets/icon.svg 同形：深色圆角底 + 双向箭头）。

用法：python3 scripts/gen-icons.py [输出目录]
默认输出到 assets/icons/。
"""

import os
import sys

from PIL import Image, ImageDraw

SIZES = [16, 32, 48, 64, 128, 256, 512]
BG = (24, 26, 31, 255)
FG = (74, 222, 128, 255)


def rounded(draw, box, radius, fill):
    draw.rounded_rectangle(box, radius=radius, fill=fill)


def draw_icon(size: int) -> Image.Image:
    img = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    u = size / 512.0
    s = lambda v: max(1, round(v * u))  # noqa: E731

    # 圆角底
    rounded(d, (0, 0, size - 1, size - 1), s(116), BG)

    # 上箭头（向右）
    rounded(d, (s(108), s(176), s(304), s(216)), s(20), FG)
    d.polygon([(s(300), s(152)), (s(364), s(196)), (s(300), s(240))], fill=FG)

    # 下箭头（向左）
    rounded(d, (s(208), s(296), s(404), s(336)), s(20), FG)
    d.polygon([(s(212), s(272)), (s(148), s(316)), (s(212), s(360))], fill=FG)

    return img


def main():
    out_dir = sys.argv[1] if len(sys.argv) > 1 else "assets/icons"
    os.makedirs(out_dir, exist_ok=True)
    for size in SIZES:
        path = os.path.join(out_dir, f"{size}x{size}.png")
        draw_icon(size).save(path)
        print(f"wrote {path}")


if __name__ == "__main__":
    main()
