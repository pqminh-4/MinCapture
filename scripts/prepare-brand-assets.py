"""
MinCapture Brand Asset Pipeline (MinLogo v2.0 — Studio Crimson Craft)
=====================================================================
Generates UI brand derivatives, high-contrast recording tray icon, and
Sequoia / Studio Crimson NSIS & WiX installer bitmaps from MinLogo v2.0:
  - assets/brand/mincapture-icon-master.png (512x512 RGBA)
  - src/assets/mincapture-logo.png          (128x128 RGBA)
  - public/favicon.png                      (64x64 RGBA)
  - src-tauri/icons/tray-rec.png            (32x32 RGBA with Studio Crimson REC dot)
  - src-tauri/icons/nsis-sidebar.bmp        (164x314 24-bit BMP — Studio Crimson Charcoal)
  - src-tauri/icons/nsis-header.bmp         (150x57  24-bit BMP — Studio Crimson Charcoal)
  - src-tauri/icons/wix-dialog.bmp          (493x312 24-bit BMP)
  - src-tauri/icons/wix-banner.bmp          (493x58  24-bit BMP)
"""

import os
import sys
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parent.parent
MINLOGO_V2_DEFAULT = Path(r"D:\Antigravity\MinDesign\assets\logos-v2\mincapture.png")
FALLBACK_SRC = ROOT / "src" / "assets" / "mincapture-logo.png"


def resolve_source_path() -> Path:
    if len(sys.argv) > 1 and not sys.argv[1].startswith("--"):
        return Path(sys.argv[1])
    env_src = os.environ.get("MINLOGO_SRC")
    if env_src:
        return Path(env_src)
    if MINLOGO_V2_DEFAULT.exists():
        return MINLOGO_V2_DEFAULT
    return FALLBACK_SRC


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


def make_studio_crimson_bg(w: int, h: int) -> Image.Image:
    """Generates a calm Sequoia Dark Charcoal (#121419) surface with subtle Studio Crimson + Warm Slate diagonal wash."""
    img = Image.new("RGB", (w, h), (18, 20, 25))
    px = img.load()
    # Top-left: #181317 (24,19,23), Mid: #121419 (18,20,25), Bottom-right: #12161E (18,22,30)
    # Subtle 2-tone diagonal wash: Studio Crimson (212,69,93) at TL -> Warm Slate (104,130,164) at BR
    for y in range(h):
        ty = y / max(1, h - 1)
        for x in range(w):
            tx = x / max(1, w - 1)
            diag = 0.5 * (tx + ty)
            if diag < 0.5:
                u = diag * 2.0
                r = 24.0 * (1.0 - u) + 18.0 * u
                g = 19.0 * (1.0 - u) + 20.0 * u
                b = 23.0 * (1.0 - u) + 25.0 * u
            else:
                u = (diag - 0.5) * 2.0
                r = 18.0 * (1.0 - u) + 18.0 * u
                g = 20.0 * (1.0 - u) + 22.0 * u
                b = 25.0 * (1.0 - u) + 30.0 * u

            # Soft Studio Crimson tint in upper-left corner
            w1 = max(0.0, 1.0 - (diag / 0.55)) * 0.085
            # Soft Warm Slate tint in lower-right corner
            w2 = max(0.0, (diag - 0.45) / 0.55) * 0.075

            r = r * (1.0 - w1 - w2) + 212.0 * w1 + 104.0 * w2
            g = g * (1.0 - w1 - w2) + 69.0 * w1 + 130.0 * w2
            b = b * (1.0 - w1 - w2) + 93.0 * w1 + 164.0 * w2

            px[x, y] = (
                int(min(255, max(0, round(r)))),
                int(min(255, max(0, round(g)))),
                int(min(255, max(0, round(b)))),
            )
    return img


def make_tray_rec_icon(master_rgba: Image.Image) -> Image.Image:
    """Creates a crisp 32x32 System Tray icon with a high-contrast Studio Crimson REC badge."""
    base = master_rgba.resize((128, 128), Image.Resampling.LANCZOS)
    draw = ImageDraw.Draw(base)
    cx, cy = 96, 96
    draw.ellipse((cx - 30, cy - 30, cx + 30, cy + 30), fill=(18, 20, 25, 255))
    draw.ellipse((cx - 22, cy - 22, cx + 22, cy + 22), fill=(212, 69, 93, 255))
    draw.ellipse((cx - 10, cy - 13, cx + 2, cy - 1), fill=(255, 214, 222, 220))
    return base.resize((32, 32), Image.Resampling.LANCZOS)


def generate_installer_bmps(master_rgba: Image.Image, icons_dir: Path):
    # 1. NSIS Sidebar (164 x 314) — Studio Crimson Craft
    sb = make_studio_crimson_bg(164, 314)
    draw = ImageDraw.Draw(sb)
    # Crisp Studio Crimson right accent hairline
    draw.line([(163, 0), (163, 314)], fill=(212, 69, 93), width=1)
    draw.line([(162, 0), (162, 314)], fill=(62, 36, 44), width=1)
    # MinLogo v2.0 centered in upper column
    icon_sb = master_rgba.resize((96, 96), Image.Resampling.LANCZOS)
    sb.paste(icon_sb, (34, 58), icon_sb)

    f_title = load_font(18, bold=True)
    f_sub = load_font(9, bold=True)
    f_tag = load_font(9, bold=False)
    draw.text((82, 176), "MinCapture", fill=(243, 244, 247), font=f_title, anchor="mm")
    draw.text((82, 196), "STUDIO EDITION", fill=(234, 120, 139), font=f_sub, anchor="mm")
    # Tactile Studio Crimson divider pill
    draw.rounded_rectangle((56, 212, 108, 214), radius=1, fill=(212, 69, 93))
    draw.text((82, 236), "Capture • Local OCR", fill=(164, 173, 188), font=f_tag, anchor="mm")
    draw.text((82, 252), "DX12 Broadcast Studio", fill=(164, 173, 188), font=f_tag, anchor="mm")
    draw.text((82, 292), "Windows 11 • Tauri v2", fill=(111, 120, 137), font=f_tag, anchor="mm")
    sb.convert("RGB").save(icons_dir / "nsis-sidebar.bmp", format="BMP")

    # 2. NSIS Header (150 x 57) — Dark Charcoal + Studio Crimson accent hairline
    hdr = make_studio_crimson_bg(150, 57)
    h_draw = ImageDraw.Draw(hdr)
    h_draw.line([(0, 56), (150, 56)], fill=(212, 69, 93), width=1)
    icon_hdr = master_rgba.resize((39, 39), Image.Resampling.LANCZOS)
    hdr.paste(icon_hdr, (101, 9), icon_hdr)
    h_draw.text((12, 18), "MinCapture", fill=(243, 244, 247), font=load_font(12, bold=True))
    h_draw.text((12, 35), "STUDIO", fill=(234, 120, 139), font=load_font(8, bold=True))
    hdr.convert("RGB").save(icons_dir / "nsis-header.bmp", format="BMP")

    # 3. WiX Dialog (493 x 312) — Left 164px Studio Crimson Column + Right Warm Porcelain canvas
    wix_d = Image.new("RGB", (493, 312), (247, 245, 244))
    sb_crop = sb.resize((164, 312), Image.Resampling.LANCZOS)
    wix_d.paste(sb_crop, (0, 0))
    wix_d.save(icons_dir / "wix-dialog.bmp", format="BMP")

    # 4. WiX Banner (493 x 58) — Warm Porcelain top banner + right MinLogo v2.0 badge
    wix_b = Image.new("RGB", (493, 58), (247, 245, 244))
    wb_draw = ImageDraw.Draw(wix_b)
    wb_draw.line([(0, 57), (493, 57)], fill=(218, 212, 214), width=1)
    icon_wb = master_rgba.resize((42, 42), Image.Resampling.LANCZOS)
    wix_b.paste(icon_wb, (440, 8), icon_wb)
    wix_b.save(icons_dir / "wix-banner.bmp", format="BMP")


def main():
    src_path = resolve_source_path()
    if not src_path.exists():
        raise FileNotFoundError(f"MinLogo v2.0 source image not found: {src_path}")

    raw = Image.open(src_path).convert("RGBA")

    # Preserve native MinLogo v2.0 alpha transparency cleanly (no legacy superellipse JPG crop)
    brand_dir = ROOT / "assets" / "brand"
    brand_dir.mkdir(parents=True, exist_ok=True)
    master_512 = raw.resize((512, 512), Image.Resampling.LANCZOS)
    master_512.save(brand_dir / "mincapture-icon-master.png", format="PNG")

    ui_assets = ROOT / "src" / "assets"
    ui_assets.mkdir(parents=True, exist_ok=True)
    raw.resize((128, 128), Image.Resampling.LANCZOS).save(
        ui_assets / "mincapture-logo.png", format="PNG"
    )

    pub_dir = ROOT / "public"
    pub_dir.mkdir(parents=True, exist_ok=True)
    raw.resize((64, 64), Image.Resampling.LANCZOS).save(
        pub_dir / "favicon.png", format="PNG"
    )

    icons_dir = ROOT / "src-tauri" / "icons"
    icons_dir.mkdir(parents=True, exist_ok=True)
    make_tray_rec_icon(raw).save(icons_dir / "tray-rec.png", format="PNG")
    generate_installer_bmps(raw, icons_dir)

    print("MinLogo v2.0 & Studio Crimson installer assets generated cleanly from:", src_path)


if __name__ == "__main__":
    main()
