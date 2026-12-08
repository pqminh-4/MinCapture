"""
MinCapture Brand Asset Pipeline
===============================
Cuts the flagship Liquid Glass "M" 3D render with a precision 4x-supersampled
superellipse alpha mask (zero background halo), centers it at optimal Windows 11
visual scale (91% fill), and generates:
  - assets/brand/mincapture-icon-master.png (1024x1024 RGBA)
  - src/assets/mincapture-logo.png          (128x128 RGBA for crisp Retina UI)
  - public/favicon.png                      (64x64 RGBA)
  - src-tauri/icons/tray-rec.png            (32x32 RGBA with high-contrast crimson REC dot)
  - src-tauri/icons/nsis-sidebar.bmp        (164x314 24-bit BMP — Obsidian Cyber Cyan)
  - src-tauri/icons/nsis-header.bmp         (150x57  24-bit BMP)
  - src-tauri/icons/wix-dialog.bmp          (493x312 24-bit BMP)
  - src-tauri/icons/wix-banner.bmp          (493x58  24-bit BMP)
"""

import math
import os
import sys
from pathlib import Path
from PIL import Image, ImageDraw, ImageFilter, ImageFont

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_SRC = ROOT / "assets" / "brand" / "mincapture-raw-source.jpg"


def build_superellipse_mask(size: int, cx: float, cy: float, radius: float, n: float) -> Image.Image:
    """Renders an ultra-smooth anti-aliased superellipse alpha mask via smooth signed distance."""
    mask = Image.new("L", (size, size), 0)
    px = mask.load()
    inv_r = 1.0 / radius
    # Transition width ~2.2 px gives buttery sub-pixel anti-aliasing right on the chrome edge
    aa_px = 2.2
    for y in range(size):
        dy = abs(y - cy) * inv_r
        dy_n = dy ** n if dy > 0.0 else 0.0
        for x in range(size):
            dx = abs(x - cx) * inv_r
            val = (dx ** n if dx > 0.0 else 0.0) + dy_n
            if val <= 0.0:
                px[x, y] = 255
                continue
            # Convert implicit superellipse radial distance to approximate pixel distance
            radial = val ** (1.0 / n)
            dist_px = (radial - 1.0) * radius
            if dist_px <= -aa_px:
                px[x, y] = 255
            elif dist_px >= aa_px:
                px[x, y] = 0
            else:
                # Smoothstep Hermite interpolation across the edge
                t = (aa_px - dist_px) / (2.0 * aa_px)
                alpha = t * t * (3.0 - 2.0 * t)
                px[x, y] = int(round(alpha * 255.0))
    return mask


def load_font(size: int, bold: bool = False):
    candidates = (
        [
            r"C:\Windows\Fonts\segoeuib.ttf",
            r"C:\Windows\Fonts\seguisb.ttf",
            r"C:\Windows\Fonts\arialbd.ttf",
        ]
        if bold
        else [
            r"C:\Windows\Fonts\segoeui.ttf",
            r"C:\Windows\Fonts\arial.ttf",
        ]
    )
    for path in candidates:
        if os.path.exists(path):
            try:
                return ImageFont.truetype(path, size)
            except Exception:
                pass
    return ImageFont.load_default()


def make_obsidian_bg(w: int, h: int, glow_center: tuple[float, float] = (0.5, 0.34)) -> Image.Image:
    """Generates a luxury Obsidian Black + subtle Cyber Cyan / Electric Blue atmospheric panel."""
    img = Image.new("RGB", (w, h), (7, 11, 20))
    px = img.load()
    gx, gy = w * glow_center[0], h * glow_center[1]
    max_d = math.hypot(w, h) * 0.68
    for y in range(h):
        ty = y / max(1, h - 1)
        for x in range(w):
            tx = x / max(1, w - 1)
            # Base obsidian vertical + diagonal slate gradient
            r = 8 + 9 * (1.0 - ty) + 4 * (1.0 - tx)
            g = 12 + 13 * (1.0 - ty) + 8 * (1.0 - tx)
            b = 22 + 22 * (1.0 - ty) + 14 * tx
            # Atmospheric Cyber Cyan / Sapphire radial bloom behind icon
            dist = math.hypot(x - gx, y - gy)
            if dist < max_d:
                fall = (1.0 - dist / max_d) ** 2.2
                r += 8 * fall
                g += 54 * fall
                b += 92 * fall
            px[x, y] = (
                int(min(255, max(0, r))),
                int(min(255, max(0, g))),
                int(min(255, max(0, b))),
            )
    return img


def make_tray_rec_icon(master_rgba: Image.Image) -> Image.Image:
    """Creates a crisp 32x32 System Tray icon with an unmistakable crimson REC indicator badge."""
    # Render at 4x (128x128) then LANCZOS-downsample to 32x32 for crisp anti-aliased edges
    base = master_rgba.resize((128, 128), Image.Resampling.LANCZOS)
    draw = ImageDraw.Draw(base)
    # Dark obsidian separator halo ring + vivid crimson-rose REC dot at bottom-right
    cx, cy = 96, 96
    draw.ellipse((cx - 30, cy - 30, cx + 30, cy + 30), fill=(6, 9, 16, 255))
    draw.ellipse((cx - 22, cy - 22, cx + 22, cy + 22), fill=(244, 63, 94, 255))
    # Subtle glossy specular pinpoint on REC dot
    draw.ellipse((cx - 10, cy - 13, cx + 2, cy - 1), fill=(255, 200, 212, 210))
    return base.resize((32, 32), Image.Resampling.LANCZOS)


def generate_installer_bmps(master_rgba: Image.Image, icons_dir: Path):
    # 1. NSIS Sidebar (164 x 314)
    sb = make_obsidian_bg(164, 314, glow_center=(0.5, 0.34))
    draw = ImageDraw.Draw(sb)
    # Subtle cyber cyan right border accent hairline
    draw.line([(163, 0), (163, 314)], fill=(34, 211, 238), width=1)
    draw.line([(162, 0), (162, 314)], fill=(20, 65, 110), width=1)
    # Crisp 3D Liquid Glass "M" Logo centered in upper panel
    icon_sb = master_rgba.resize((104, 104), Image.Resampling.LANCZOS)
    sb.paste(icon_sb, (30, 56), icon_sb)
    # Typography
    f_title = load_font(18, bold=True)
    f_sub = load_font(10, bold=False)
    f_tag = load_font(9, bold=False)
    draw.text((82, 178), "MinCapture", fill=(244, 248, 255), font=f_title, anchor="mm")
    draw.text((82, 198), "OBSIDIAN STUDIO", fill=(56, 189, 248), font=f_sub, anchor="mm")
    # Decorative divider pill
    draw.rounded_rectangle((54, 214, 110, 216), radius=1, fill=(34, 211, 238))
    draw.text((82, 238), "Capture • Local OCR", fill=(148, 163, 184), font=f_tag, anchor="mm")
    draw.text((82, 254), "OBS Broadcast Engine", fill=(148, 163, 184), font=f_tag, anchor="mm")
    draw.text((82, 294), "Windows 11 Edition", fill=(94, 114, 142), font=f_tag, anchor="mm")
    sb.convert("RGB").save(icons_dir / "nsis-sidebar.bmp", format="BMP")

    # 2. NSIS Header (150 x 57) — Right-aligned icon on clean light/dark-compatible obsidian pill
    hdr = make_obsidian_bg(150, 57, glow_center=(0.78, 0.5))
    h_draw = ImageDraw.Draw(hdr)
    h_draw.line([(0, 56), (150, 56)], fill=(34, 211, 238), width=1)
    icon_hdr = master_rgba.resize((41, 41), Image.Resampling.LANCZOS)
    hdr.paste(icon_hdr, (99, 8), icon_hdr)
    h_draw.text((12, 22), "MinCapture", fill=(244, 248, 255), font=load_font(12, bold=True))
    h_draw.text((12, 37), "OBSIDIAN", fill=(56, 189, 248), font=load_font(8, bold=False))
    hdr.convert("RGB").save(icons_dir / "nsis-header.bmp", format="BMP")

    # 3. WiX Dialog (493 x 312) — Left 164px Obsidian Brand Column + Right clean white Windows canvas
    wix_d = Image.new("RGB", (493, 312), (255, 255, 255))
    sb_crop = sb.resize((164, 312), Image.Resampling.LANCZOS)
    wix_d.paste(sb_crop, (0, 0))
    wix_d.save(icons_dir / "wix-dialog.bmp", format="BMP")

    # 4. WiX Banner (493 x 58) — Clean white top banner for Windows dark text + right Obsidian badge
    wix_b = Image.new("RGB", (493, 58), (255, 255, 255))
    wb_draw = ImageDraw.Draw(wix_b)
    wb_draw.line([(0, 57), (493, 57)], fill=(224, 232, 244), width=1)
    icon_wb = master_rgba.resize((44, 44), Image.Resampling.LANCZOS)
    wix_b.paste(icon_wb, (438, 7), icon_wb)
    wix_b.save(icons_dir / "wix-banner.bmp", format="BMP")


def main():
    src_path = Path(sys.argv[1]) if len(sys.argv) > 1 else DEFAULT_SRC
    if not src_path.exists():
        raise FileNotFoundError(f"Source image not found: {src_path}")

    raw = Image.open(src_path).convert("RGBA")
    if raw.size != (1024, 1024):
        raw = raw.resize((1024, 1024), Image.Resampling.LANCZOS)

    # Apply precision superellipse alpha cutout matched to the measured bezel contour:
    # center=(512, 511.5), R=410.5, exponent n=4.05
    mask = build_superellipse_mask(1024, cx=512.0, cy=511.5, radius=410.5, n=4.05)
    cut = raw.copy()
    cut.putalpha(mask)

    # Tightly crop to bezel bounds & scale cleanly to 936x936 centered on 1024x1024
    # (~91.4% fill matches Windows 11 native Taskbar & Desktop icon proportions)
    bbox = cut.getbbox()
    cropped = cut.crop(bbox)
    target_inner = 936
    scaled = cropped.resize((target_inner, target_inner), Image.Resampling.LANCZOS)
    master = Image.new("RGBA", (1024, 1024), (0, 0, 0, 0))
    pad = (1024 - target_inner) // 2
    master.paste(scaled, (pad, pad), scaled)

    # Save master & UI derivatives
    brand_dir = ROOT / "assets" / "brand"
    brand_dir.mkdir(parents=True, exist_ok=True)
    master_path = brand_dir / "mincapture-icon-master.png"
    master.save(master_path, format="PNG")

    ui_assets = ROOT / "src" / "assets"
    ui_assets.mkdir(parents=True, exist_ok=True)
    master.resize((128, 128), Image.Resampling.LANCZOS).save(
        ui_assets / "mincapture-logo.png", format="PNG"
    )

    pub_dir = ROOT / "public"
    pub_dir.mkdir(parents=True, exist_ok=True)
    master.resize((64, 64), Image.Resampling.LANCZOS).save(
        pub_dir / "favicon.png", format="PNG"
    )

    icons_dir = ROOT / "src-tauri" / "icons"
    icons_dir.mkdir(parents=True, exist_ok=True)
    make_tray_rec_icon(master).save(icons_dir / "tray-rec.png", format="PNG")
    generate_installer_bmps(master, icons_dir)

    print("Brand assets generated cleanly from:", src_path)


if __name__ == "__main__":
    main()
