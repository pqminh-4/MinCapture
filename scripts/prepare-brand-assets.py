"""
MinCapture Brand Asset Pipeline (MinLogo v2.0 — Sequoia Studio Crimson Craft)
=============================================================================
Renders crisp 4x-supersampled UI brand derivatives, high-contrast recording
tray icon, and Sequoia Studio Crimson + Warm Porcelain NSIS & WiX installer
artwork from MinLogo v2.0:
  - assets/brand/mincapture-icon-master.png (512x512 RGBA)
  - src/assets/mincapture-logo.png          (128x128 RGBA)
  - public/favicon.png                      (64x64 RGBA)
  - src-tauri/icons/tray-rec.png            (32x32 RGBA with Studio Crimson REC dot)
  - src-tauri/icons/nsis-sidebar.bmp        (164x314 24-bit BMP — 4x SSAA)
  - src-tauri/icons/nsis-header.bmp         (150x57  24-bit BMP — 4x SSAA)
  - src-tauri/icons/wix-dialog.bmp          (493x312 24-bit BMP — 4x SSAA)
  - src-tauri/icons/wix-banner.bmp          (493x58  24-bit BMP — 4x SSAA)
"""

import os
import sys
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parent.parent
MINLOGO_V2_DEFAULT = Path(r"D:\Antigravity\MinDesign\assets\logos-v2\mincapture.png")
FALLBACK_SRC = ROOT / "src" / "assets" / "mincapture-logo.png"
SSAA = 4


def resolve_source_path() -> Path:
    for arg in sys.argv[1:]:
        if not arg.startswith("--"):
            return Path(arg)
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
    """Sequoia Dark Charcoal (#121419) with calm 2-tone diagonal Studio Crimson + Warm Slate wash."""
    # Compute smooth gradient at 1x resolution then upscale cleanly with BICUBIC for speed & zero banding
    gw = max(64, w // 2)
    gh = max(48, h // 2)
    small = Image.new("RGB", (gw, gh), (18, 20, 25))
    px = small.load()
    for y in range(gh):
        ty = y / max(1, gh - 1)
        for x in range(gw):
            tx = x / max(1, gw - 1)
            diag = 0.5 * (tx + ty)
            if diag < 0.5:
                u = diag * 2.0
                r = 25.0 * (1.0 - u) + 18.0 * u
                g = 19.0 * (1.0 - u) + 20.0 * u
                b = 23.0 * (1.0 - u) + 25.0 * u
            else:
                u = (diag - 0.5) * 2.0
                r = 18.0 * (1.0 - u) + 18.0 * u
                g = 20.0 * (1.0 - u) + 22.0 * u
                b = 25.0 * (1.0 - u) + 31.0 * u

            w1 = max(0.0, 1.0 - (diag / 0.55)) * 0.095
            w2 = max(0.0, (diag - 0.45) / 0.55) * 0.08
            r = r * (1.0 - w1 - w2) + 212.0 * w1 + 104.0 * w2
            g = g * (1.0 - w1 - w2) + 69.0 * w1 + 130.0 * w2
            b = b * (1.0 - w1 - w2) + 93.0 * w1 + 164.0 * w2
            px[x, y] = (
                int(min(255, max(0, round(r)))),
                int(min(255, max(0, round(g)))),
                int(min(255, max(0, round(b)))),
            )
    return small.resize((w, h), Image.Resampling.BICUBIC)


def make_tray_rec_icon(master_rgba: Image.Image) -> Image.Image:
    """Crisp 32x32 System Tray icon with a high-contrast Studio Crimson REC badge."""
    base = master_rgba.resize((128, 128), Image.Resampling.LANCZOS)
    draw = ImageDraw.Draw(base)
    cx, cy = 96, 96
    draw.ellipse((cx - 30, cy - 30, cx + 30, cy + 30), fill=(18, 20, 25, 255))
    draw.ellipse((cx - 22, cy - 22, cx + 22, cy + 22), fill=(212, 69, 93, 255))
    draw.ellipse((cx - 10, cy - 13, cx + 2, cy - 1), fill=(255, 214, 222, 220))
    return base.resize((32, 32), Image.Resampling.LANCZOS)


def render_sidebar_ssaa(master_rgba: Image.Image, target_w: int, target_h: int) -> Image.Image:
    s = SSAA
    w, h = target_w * s, target_h * s
    sb = make_studio_crimson_bg(w, h).convert("RGBA")
    overlay = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    draw = ImageDraw.Draw(overlay)

    # Tactile frosted card container behind MinLogo v2.0 (Sequoia Craft aesthetic)
    card_x0, card_y0, card_x1, card_y1 = 22 * s, 30 * s, (target_w - 22) * s, 146 * s
    draw.rounded_rectangle(
        (card_x0, card_y0, card_x1, card_y1),
        radius=18 * s,
        fill=(28, 31, 39, 190),
        outline=(244, 240, 242, 34),
        width=s,
    )
    # Crisp 1px top specular highlight
    draw.line(
        [(card_x0 + 16 * s, card_y0 + s), (card_x1 - 16 * s, card_y0 + s)],
        fill=(255, 255, 255, 42),
        width=s,
    )

    # MinLogo v2.0 centered in frosted card
    logo_sz = 84 * s
    icon_sb = master_rgba.resize((logo_sz, logo_sz), Image.Resampling.LANCZOS)
    overlay.alpha_composite(icon_sb, ((w - logo_sz) // 2, 46 * s))

    # Title & Studio Crimson pill badge
    f_title = load_font(18 * s, bold=True)
    f_badge = load_font(8 * s, bold=True)
    f_feat = load_font(9 * s, bold=False)
    f_foot = load_font(8 * s, bold=False)

    draw.text((w // 2, 168 * s), "MinCapture", fill=(243, 244, 247, 255), font=f_title, anchor="mm")

    pill_x0, pill_y0, pill_x1, pill_y1 = 34 * s, 184 * s, (target_w - 34) * s, 202 * s
    draw.rounded_rectangle(
        (pill_x0, pill_y0, pill_x1, pill_y1),
        radius=9 * s,
        fill=(212, 69, 93, 42),
        outline=(212, 69, 93, 128),
        width=s,
    )
    draw.text((w // 2, 193 * s), "STUDIO EDITION", fill=(234, 120, 139, 255), font=f_badge, anchor="mm")

    # Feature list with subtle Studio Crimson / Warm Slate dots
    features = [
        ("Capture & Offline OCR", (212, 69, 93, 255)),
        ("DX12 Broadcast 60 FPS", (216, 150, 50, 255)),
        ("Virtual Camera x64", (104, 130, 164, 255)),
    ]
    y_base = 224 * s
    for idx, (label, dot_col) in enumerate(features):
        cy = y_base + idx * 18 * s
        cx = 22 * s
        r = 2.5 * s
        draw.ellipse((cx - r, cy - r, cx + r, cy + r), fill=dot_col)
        draw.text((31 * s, cy), label, fill=(176, 185, 200, 255), font=f_feat, anchor="lm")

    # Subtle bottom rule & footer
    draw.line([(20 * s, 282 * s), ((target_w - 20) * s, 282 * s)], fill=(244, 240, 242, 24), width=s)
    draw.text((w // 2, 296 * s), "Windows 11 • Tauri v2", fill=(118, 127, 145, 255), font=f_foot, anchor="mm")

    # Crisp Studio Crimson right accent edge
    draw.rectangle((w - s, 0, w, h), fill=(212, 69, 93, 255))
    draw.rectangle((w - 2 * s, 0, w - s, h), fill=(62, 36, 44, 255))

    composed = Image.alpha_composite(sb, overlay).convert("RGB")
    return composed.resize((target_w, target_h), Image.Resampling.LANCZOS)


def render_header_ssaa(master_rgba: Image.Image, target_w: int, target_h: int) -> Image.Image:
    s = SSAA
    w, h = target_w * s, target_h * s
    hdr = make_studio_crimson_bg(w, h).convert("RGBA")
    overlay = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    draw = ImageDraw.Draw(overlay)

    logo_sz = 38 * s
    icon_hdr = master_rgba.resize((logo_sz, logo_sz), Image.Resampling.LANCZOS)
    overlay.alpha_composite(icon_hdr, (102 * s, 9 * s))

    draw.text((12 * s, 22 * s), "MinCapture", fill=(243, 244, 247, 255), font=load_font(12 * s, bold=True), anchor="lm")
    draw.text((12 * s, 38 * s), "STUDIO CRIMSON", fill=(234, 120, 139, 255), font=load_font(7 * s, bold=True), anchor="lm")
    draw.rectangle((0, h - s, w, h), fill=(212, 69, 93, 255))

    composed = Image.alpha_composite(hdr, overlay).convert("RGB")
    return composed.resize((target_w, target_h), Image.Resampling.LANCZOS)


def generate_installer_bmps(master_rgba: Image.Image, icons_dir: Path):
    # 1. NSIS Sidebar (164 x 314)
    sb = render_sidebar_ssaa(master_rgba, 164, 314)
    sb.save(icons_dir / "nsis-sidebar.bmp", format="BMP")

    # 2. NSIS Header (150 x 57)
    hdr = render_header_ssaa(master_rgba, 150, 57)
    hdr.save(icons_dir / "nsis-header.bmp", format="BMP")

    # 3. WiX Dialog (493 x 312) — Left 164px Studio Crimson Column + Right Warm Porcelain canvas
    wix_d = Image.new("RGB", (493, 312), (247, 245, 244))
    sb_wix = render_sidebar_ssaa(master_rgba, 164, 312)
    wix_d.paste(sb_wix, (0, 0))
    wix_d.save(icons_dir / "wix-dialog.bmp", format="BMP")

    # 4. WiX Banner (493 x 58) — 4x SSAA Warm Porcelain top banner + right MinLogo v2.0 badge
    s = SSAA
    bw, bh = 493 * s, 58 * s
    wix_b = Image.new("RGBA", (bw, bh), (247, 245, 244, 255))
    wb_draw = ImageDraw.Draw(wix_b)
    wb_draw.rectangle((0, bh - s, bw, bh), fill=(214, 208, 210, 255))
    wb_draw.rectangle((0, bh - 2 * s, 120 * s, bh), fill=(184, 51, 74, 255))
    icon_wb = master_rgba.resize((42 * s, 42 * s), Image.Resampling.LANCZOS)
    wix_b.alpha_composite(icon_wb, (440 * s, 8 * s))
    wix_b.convert("RGB").resize((493, 58), Image.Resampling.LANCZOS).save(
        icons_dir / "wix-banner.bmp", format="BMP"
    )


def main():
    src_path = resolve_source_path()
    if not src_path.exists():
        raise FileNotFoundError(f"MinLogo v2.0 source image not found: {src_path}")

    raw = Image.open(src_path).convert("RGBA")

    brand_dir = ROOT / "assets" / "brand"
    brand_dir.mkdir(parents=True, exist_ok=True)
    raw.resize((512, 512), Image.Resampling.LANCZOS).save(
        brand_dir / "mincapture-icon-master.png", format="PNG"
    )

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

    print("4x SSAA MinLogo v2.0 & Sequoia Studio Crimson installer assets generated from:", src_path)


if __name__ == "__main__":
    main()
