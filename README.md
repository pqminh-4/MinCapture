<p align="center">
  <img src="assets/brand/mincapture-icon-master.png" alt="MinCapture Obsidian Liquid Glass Logo" width="128" height="128" />
</p>

# MinCapture — Obsidian Frosted-Glass Capture, Screen Recorder & Local OCR Studio

**MinCapture** là ứng dụng chụp ảnh màn hình, chú thích vector, quay màn hình 60 FPS tăng tốc GPU và nhận diện chữ cục bộ (100% Offline OCR) được xây dựng chuyên sâu cho **Windows 11** bằng **Tauri v2 (Rust + React 19 + TypeScript + Tailwind CSS v4)**.

## Tính năng nổi bật

- **Giao diện kính mờ Obsidian (Windows 11 Native DWM Acrylic)**: Hiệu ứng xuyên thấu thật từ Windows DWM, bo góc chuẩn Windows 11, 3 bộ màu nhấn sang trọng (*Liquid Cyan*, *Obsidian Violet*, *Titanium Gold*), font cục bộ 100% offline (*Plus Jakarta Sans* + *JetBrains Mono*) với CSP nghiêm ngặt và hỗ trợ song ngữ **Tiếng Việt / English**.
- **Chụp ảnh màn hình thông minh**:
  - Chụp vùng chọn tự do trên đa màn hình hỗn hợp DPI với **Kính lúp 8x** và tự động bắt viền cửa sổ chính xác (`DWMWA_EXTENDED_FRAME_BOUNDS`).
  - Chụp toàn màn hình tức thì, chụp hẹn giờ (3s / 5s / 10s), **Chụp cuộn trang dài** tự động ghép ảnh không đường nối.
  - **Lấy mã màu Eyedropper** (HEX / RGB / HSL / OKLCH) và **Quét mã QR / Barcode offline** (`rxing`).
  - **Ghim ảnh nổi lên màn hình (Pin-to-Screen)** hỗ trợ phóng to 25%–400%, chỉnh độ mờ (`Ctrl + Scroll`) và quét OCR trực tiếp trên ảnh đang ghim.
- **Obsidian Annotation Studio & Beautify**:
  - Bộ công cụ chú thích vector không vỡ hình (Mũi tên, Khung, Elip, Đường thẳng, Bút vẽ mượt, Bút dạ quang, Văn bản đa dòng inline, Đánh số bước `1-2-3`, Cắt ảnh xem trước trực tiếp, kéo góc/đầu mũi tên co giãn, Zoom/Pan và Undo/Redo 60 bước).
  - Công cụ bảo mật dữ liệu nhạy cảm: **Làm mờ (Gaussian Blur)**, **Khảm (Pixelate)**, **Che đặc (Redact)** đốt cứng vào pixel khi xuất.
  - **Beautify Mockup**: 6 phối màu nền kính mờ sang trọng, tùy chỉnh lề, bo góc, bóng đổ, khung cửa sổ và tỷ lệ khung hình.
- **OCR Cục bộ 100% Offline & Tìm kiếm FTS5**:
  - Suy luận trực tiếp trong Rust bằng **ONNX Runtime (`ort`)** với bộ model **PP-OCRv5** (~12.9 MB tải 1 lần, xác thực SHA-256 hoặc import `.onnx` thủ công) kèm chế độ dự phòng **Windows OCR gốc**.
  - **Snip-to-OCR** (`Ctrl+Shift+O`) với hiệu ứng tia laser quét, tự động sao chép Clipboard, giữ nguyên thụt đầu dòng cho ảnh chụp code, và lập chỉ mục **SQLite FTS5** cho phép tìm kiếm ảnh chụp theo chữ nằm bên trong ảnh.
- **MinCapture Broadcast Studio (chuẩn OBS Studio)**:
  - **Cảnh & Nguồn đa lớp tăng tốc GPU (`wgpu` DX12 + `windows-capture` WGC + `nokhwa` Media Foundation)**: Hỗ trợ 7 loại nguồn (Màn hình, Cửa sổ cụ thể theo HWND, Webcam, Hình ảnh/Logo, Văn bản động `{TIME}`/`{REC_TIMER}`, Nền Gradient Obsidian, Media MP4/WebM/GIF), kéo thả/co giãn/cắt viền + đường gióng từ tính trực tiếp trên Canvas.
  - **Chế độ Studio (Preview / Program + Thanh kéo T-Bar)** & **Hiệu ứng chuyển cảnh GPU** (*Cut*, *Fade*, *Slide Trái/Phải*, *Obsidian Wipe*, *Zoom*).
  - **Bộ lọc hình ảnh thời gian thực (WGSL)**: *Chroma Key* (tách phông xanh YCbCr + khử ám viền), *Chỉnh màu*, và *Bo góc SDF + Viền phát sáng Obsidian*.
  - **Bàn trộn âm thanh đa kênh (WASAPI + Rust DSP)**: Đồng hồ Peak/RMS Stereo 3 màu (Xanh/Vàng/Đỏ), lọc ồn AI cục bộ **RNNoise (`nnnoiseless`)**, *Noise Gate*, *Compressor*, *Sync Offset (ms)*, *Limiter*, và **Ma trận đa Track (Track 1–4)** tách riêng âm thanh Game / Micro khi hậu kỳ.
  - **Đầu ra nâng cao & Tách cửa sổ đa màn hình**: Mã hóa NVENC H.264/HEVC/AV1 hoặc x264 (CBR/VBR/CQP), ghi `.mkv` chống mất dữ liệu kèm tự động Remux sang `.mp4`, **Replay Buffer (30–120 giây)** lưu highlight tức thì (`Ctrl+Shift+B`), phát trực tiếp **RTMP Livestream** (YouTube / Twitch / Facebook / Kick / Custom), và nút **Tách cửa sổ Broadcast Studio** đặt sang màn hình phụ.
- **Quay màn hình nhanh 60 FPS GPU & Tiện ích hậu kỳ**:
  - Quay nhanh vùng chọn/toàn màn hình (`Ctrl+Shift+R`) với thanh điều khiển nổi **ẩn hoàn toàn khỏi video** (`WDA_EXCLUDEFROMCAPTURE`), hỗ trợ **Pause/Resume** an toàn theo phân đoạn `.mkv`, **Webcam nổi** (Tròn / Squircle / Bo góc), **Click & Keystroke HUD**, và trình **Cắt video / Xuất GIF 2-Pass / Animated WebP**.

## Khởi chạy & Đóng gói

```powershell
# Cài đặt phụ thuộc frontend
pnpm install

# Chạy chế độ phát triển (Tauri v2 + Vite HMR)
pnpm tauri dev

# Chạy toàn bộ kiểm thử tự động
pnpm test
pnpm build
cd src-tauri; cargo test

# Đóng gói bộ cài đặt Windows (.exe NSIS / .msi)
pnpm tauri build
```

## Phím tắt mặc định (có thể tùy chỉnh trong Cài đặt)

| Phím tắt | Chức năng |
| :--- | :--- |
| `Ctrl+Shift+A` | Chụp vùng chọn / Cửa sổ thông minh |
| `Ctrl+Shift+F` | Chụp toàn màn hình chính |
| `Ctrl+Shift+O` | Quét chữ OCR cục bộ (Snip-to-OCR) |
| `Ctrl+Shift+S` | Chụp cuộn trang dài |
| `Ctrl+Shift+C` | Lấy mã màu Eyedropper |
| `Ctrl+Shift+R` | Quay nhanh màn hình 60 FPS |
| `Ctrl+Shift+B` | Lưu tức thì Replay Buffer (Broadcast Studio) |
| `Ctrl+Alt+1 / 2 / 3` | Chuyển nhanh Cảnh 1 / 2 / 3 (tùy chỉnh trong Broadcast Studio) |
| `Ctrl+Shift+P` | Ghim ảnh gần nhất lên màn hình |

## Tự động cập nhật & Quy trình Phát hành (Auto-Updater & Releases)

MinCapture tích hợp `tauri-plugin-updater` ký số **Ed25519 (Minisign)** qua GitHub Releases:

- Ứng dụng tự kiểm tra bản mới (sau khi khởi động 8 giây ở bản Release, có thể bật/tắt trong **Cài đặt → Hệ thống & Thành phần** hoặc kiểm tra thủ công qua System Tray).
- Mọi bản cập nhật đều được xác thực chữ ký mật mã Ed25519 trong Rust backend (giữ nguyên CSP 100% offline), tự động chặn cài đặt nếu đang quay màn hình/livestream và giải phóng sạch tiến trình nền (`shutdown_all`) trước khi chạy bộ cài NSIS `passive` (kèm đăng ký lại `mincapture-vcam64.dll`).

### Phát hành phiên bản mới (1 lệnh)

```powershell
# 1. Đồng bộ số phiên bản ở package.json, tauri.conf.json và Cargo.toml
powershell -ExecutionPolicy Bypass -File ./scripts/bump-version.ps1 0.2.0

# 2. Commit & đẩy tag để kích hoạt GitHub Actions (.github/workflows/release.yml)
git add package.json src-tauri/tauri.conf.json src-tauri/Cargo.toml src-tauri/Cargo.lock
git commit -m "chore(release): bump version to v0.2.0"
git tag v0.2.0
git push origin main --tags
```

> Lưu ý: Giữ bản sao lưu an toàn của khóa bí mật ký cập nhật tại `%USERPROFILE%\.tauri\mincapture.key` (không commit vào Git). Khóa bí mật này đã được cấu hình sẵn trong GitHub Actions Secret `TAURI_SIGNING_PRIVATE_KEY`.
