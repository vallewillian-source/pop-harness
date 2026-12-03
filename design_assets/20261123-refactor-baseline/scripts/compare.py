#!/usr/bin/env python3
import sys
import os
import glob
from PIL import Image, ImageChops, ImageDraw

COLOR_TOLERANCE = 12

MAX_UNEXPECTED_PIXELS = 15

VOLATILE_REGIONS = {
    "01-login.png": [
        {"name": "Login: instance port", "box": (645, 512, 690, 528)},
    ],

    "02-orgs-list.png": [
        {"name": "Topbar: memory/engine chip", "box": (1040, 10, 1280, 48)},
        {"name": "Orgs: telemetry (uptime/RAM)", "box": (1160, 180, 1420, 205)},
    ],

    "03-orgs-inspector.png": [
        {"name": "Topbar: memory/engine chip", "box": (1040, 10, 1280, 48)},
        {"name": "Orgs: telemetry (uptime/RAM)", "box": (780, 225, 1040, 250)},
    ],

    "04-agent-instructions.png": [],

    "05-agent-knowledge-base.png": [],

    "06-chat-test.png": [],

    "07-operation.png": [
        {"name": "Topbar: memory/engine chip", "box": (1040, 10, 1280, 48)},
        {"name": "Operation: update timestamp", "box": (1170, 100, 1304, 136)},
        {"name": "Operation: uptime", "box": (730, 298, 880, 318)},
        {"name": "Operation: process memory in use", "box": (730, 663, 880, 683)},
    ],

    "08-agent-instructions-1280.png": [],
}

def compare_dirs(dir1, dir2):
    print("==================================================")
    print("Checking stability between captures:")
    print(f"Base:    {dir1}")
    print(f"Segunda: {dir2}")
    print("==================================================")

    if not os.path.isdir(dir1):
        print(f"ERROR: base directory not found: {dir1}")
        sys.exit(1)
    if not os.path.isdir(dir2):
        print(f"ERROR: comparison directory not found: {dir2}")
        sys.exit(1)

    files1 = sorted(glob.glob(os.path.join(dir1, "*.png")))
    if not files1:
        print(f"ERRO: Nenhuma imagem encontrada em {dir1}")
        sys.exit(1)

    all_stable = True
    for p1 in files1:
        fname = os.path.basename(p1)
        p2 = os.path.join(dir2, fname)
        if not os.path.exists(p2):
            print(f"[FAIL] {fname}: arquivo ausente na segunda captura ({p2})")
            all_stable = False
            continue

        try:
            im1 = Image.open(p1).convert("RGB")
            im2 = Image.open(p2).convert("RGB")
        except Exception as e:
            print(f"[FAIL] {fname}: could not load images: {e}")
            all_stable = False
            continue

        if im1.size != im2.size:
            print(f"[FAIL] {fname}: different dimensions ({im1.size} vs {im2.size})")
            all_stable = False
            continue

        diff = ImageChops.difference(im1, im2)
        r, g, b = diff.split()[:3]
        max_diff = ImageChops.lighter(ImageChops.lighter(r, g), b)
        thresh = max_diff.point(lambda p: 255 if p > COLOR_TOLERANCE else 0)

        bbox = thresh.getbbox()
        if bbox is None:
            print(f"[OK] {fname}: 100% IDENTICAL (zero differences)")
            continue

        allowed_regions = VOLATILE_REGIONS.get(fname, [])

        unexpected_thresh = thresh.copy()
        draw_unexp = ImageDraw.Draw(unexpected_thresh)
        for reg in allowed_regions:
            draw_unexp.rectangle(reg["box"], fill=0)

        unexpected_bbox = unexpected_thresh.getbbox()
        unexpected_pixels = 0
        if unexpected_bbox is not None:
            crop_unexp = unexpected_thresh.crop(unexpected_bbox)
            unexpected_pixels = sum(1 for p in crop_unexp.tobytes() if p > 0)

        if unexpected_pixels > MAX_UNEXPECTED_PIXELS:
            x1, y1, x2, y2 = unexpected_bbox
            w = x2 - x1
            h = y2 - y1
            print(f"[FAIL] {fname}: {unexpected_pixels} pixels changed outside the volatile regions")
            print(f"       Caixa delimitadora: [x={x1}, y={y1}, w={w}, h={h}]")
            all_stable = False
        else:
            vmask = Image.new("L", thresh.size, 0)
            vdraw = ImageDraw.Draw(vmask)
            for reg in allowed_regions:
                vdraw.rectangle(reg["box"], fill=255)
            volatile_diff = ImageChops.darker(thresh, vmask)
            v_bbox = volatile_diff.getbbox()
            if v_bbox is not None:
                v_crop = volatile_diff.crop(v_bbox)
                v_pixels = sum(1 for p in v_crop.tobytes() if p > 0)
                vx1, vy1, vx2, vy2 = v_bbox
                vw = vx2 - vx1
                vh = vy2 - vy1
                reg_names = [reg["name"] for reg in allowed_regions]
                print(f"[VOLATILE] {fname}: {v_pixels} pixels in documented dynamic fields ({', '.join(reg_names)})")
                print(f"          Caixa: [x={vx1}, y={vy1}, w={vw}, h={vh}]")
            else:
                print(f"[OK] {fname}: identical (residual differences within the noise tolerance)")

    print("==================================================")
    if not all_stable:
        print("FAILURE: visual divergences detected outside the expected regions.")
        print("==================================================")
        sys.exit(1)
    else:
        print("Stability check finished successfully!")
        print("==================================================")
        sys.exit(0)

if __name__ == "__main__":
    if len(sys.argv) < 3:
        print("Uso: compare.py <dir1> <dir2>")
        sys.exit(1)
    compare_dirs(sys.argv[1], sys.argv[2])
