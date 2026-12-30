<p align="center">
  <img src="assets/brand/mincapture-icon-master.png" alt="MinCapture MinLogo v2.0" width="128" height="128" />
</p>

# MinCapture — Studio Crimson Capture, Local OCR & DX12 Broadcast Studio

**MinCapture** là bộ công cụ desktop Windows 11 kết hợp chụp màn hình 6 chế độ, Annotation Studio vector + Beautify, quay màn hình 60 FPS tăng tốc GPU, phòng thu phát sóng chuẩn OBS (`wgpu` DX12 + DirectShow Virtual Camera 64-bit) và nhận diện chữ 100% Offline OCR — xây dựng trên kiến trúc **Tauri v2 + React 19 + Rust Workspace (`mincapture-core`)**.

## Kiến trúc Workspace

- `crates/mincapture-core`: Lõi Rust (WGC/DXGI Capture, `wgpu` DX12 GPU Compositor Zero-JPEG preview, WASAPI 4-Track Audio Mixer + RNNoise/Gate/Compressor/Limiter, PP-OCRv5 ONNX + WinRT Fallback, SQLite FTS5, FFmpeg pipeline/trimmer, DirectShow Shared-Memory Virtual Cam).
- `src-tauri`: Ứng dụng Tauri v2 đa cửa sổ (7 cửa sổ đồng bộ theme & DWM Acrylic Vibrancy, Binary IPC preview, `tauri-plugin-updater` Ed25519, `tauri-plugin-notification`, `tauri-plugin-autostart`).
- `src`: Giao diện React 19 + Tailwind CSS v4 theo hệ thẩm mỹ **Studio Crimson Craft** (Dark Charcoal `#121419` & **Warm Porcelain Light** `#F7F5F4`), đồng bộ 3 bảng accent động & song ngữ Tiếng Việt / English.
- `vcam-filter`: Bộ lọc nguồn DirectShow 64-bit C++ (`mincapture-vcam64.dll`) kèm harness kiểm thử COM `test_vcam_com.exe`.

## Tính năng nổi bật

- **Studio Crimson Craft & Warm Porcelain Light (7 cửa sổ đồng bộ)**: Chuyển tức thì Dark / Light / System trên toàn bộ cửa sổ chính, Broadcast Popout, Overlay, Pin, Recorder HUD, Webcam và Input HUD; tích hợp **Command Palette (`Ctrl+K`)** và thông báo OS bản địa khi ẩn dưới khay hệ thống.
- **6 chế độ chụp thông minh**:
  - Chụp vùng chọn đa màn hình hỗn hợp DPI với **Kính lúp 8x**, tự động bắt viền cửa sổ và 8 tay nắm chỉnh lại vùng chọn.
  - Chụp toàn màn hình đa màn hình, hẹn giờ (`0s / 3s / 5s / 10s`), **Chụp cuộn trang dài** tự động ghép ảnh.
  - **Eyedropper** (`HEX / RGB / HSL / OKLCH`), **Quét mã QR/Barcode offline** (`rxing`), và **Pin-to-Screen** hỗ trợ OCR trực tiếp.
- **Annotation Studio & Beautify**:
  - Đầy đủ công cụ vector (Mũi tên, Khung, Elip, Đường thẳng, Bút vẽ, Highlight, Text đa dòng inline, Đánh số bước, Blur, Pixelate, Redact, Non-destructive Crop, Zoom/Pan, Undo/Redo) kèm 6 nền Beautify & khung cửa sổ.
- **100% Offline OCR & SQLite FTS5**:
  - Nhận diện chữ Tiếng Việt có dấu + Tiếng Anh + Code bằng **PP-OCRv5 ONNX Runtime (`ort`)** xác thực SHA-256 + dự phòng WinRT OCR, tìm kiếm toàn văn trong Thư viện.
- **Broadcast Studio `wgpu` DX12 60 FPS & Virtual Camera 64-bit**:
  - 7 loại nguồn, Studio Mode (Preview / Program + T-Bar), luồng xem trước **Zero-JPEG Binary IPC** tự tạm dừng khi ẩn xuống khay, Chroma Key WGSL, Audio DSP 4-Track (RNNoise AI, Gate, Compressor, Limiter), Replay Buffer, RTMP Livestream và `mincapture-vcam64.dll` (Zoom / Chrome / Teams / OBS).
- **Quay màn hình nhanh 60 FPS & Video Trimmer**:
  - HUD ẩn khỏi video (`WDA_EXCLUDEFROMCAPTURE`), Webcam PiP, Input HUD sóng click chuột toàn màn hình, và trình cắt xuất **MP4 / GIF 2-Pass / Animated WebP**.

## Khởi chạy & Kiểm định

```powershell
# 1. Cài đặt dependencies & biên dịch Virtual Camera DirectShow 64-bit
pnpm install --frozen-lockfile
pnpm run build:vcam

# 2. Chạy cổng kiểm định Frontend & Rust Workspace
pnpm test
pnpm run build
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# 3. Chạy phát triển hoặc đóng gói bộ cài Windows (NSIS + MSI)
pnpm tauri dev
pnpm tauri build --bundles "nsis,msi"
```

## Tự động cập nhật (Ed25519) & Phát hành

MinCapture sử dụng `tauri-plugin-updater` đối chiếu manifest `latest.json` trên GitHub Releases với xác thực chữ ký **Ed25519 (Minisign)** trước khi khởi chạy bộ cài NSIS (`perMachine`, tự động đăng ký `mincapture-vcam64.dll`). Bản `.msi` (WiX Custom Action) và bản Portable `.zip` (`portable.flag`) cũng được đóng gói tự động trên GitHub Actions.

```powershell
# 1. Đồng bộ số phiên bản trên toàn bộ workspace
powershell -ExecutionPolicy Bypass -File ./scripts/bump-version.ps1 0.6.0

# 2. Commit & đẩy tag để kích hoạt GitHub Actions (.github/workflows/release.yml)
git add Cargo.toml Cargo.lock package.json src-tauri/tauri.conf.json src/stores/useAppStore.ts src/lib/tauri-runtime.ts
git commit -m "chore(release): bump version to v0.6.0"
git tag -a v0.6.0 -m "MinCapture v0.6.0"
git push origin main v0.6.0
```
