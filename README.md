<p align="center">
  <img src="assets/brand/mincapture-icon-master.png" alt="MinCapture Aurora Liquid Glass Logo" width="128" height="128" />
</p>

# MinCapture — Windows 11 Native Capture, Local OCR & DX12 Broadcast Studio

**MinCapture** là ứng dụng chụp ảnh màn hình, chú thích vector, quay màn hình 60 FPS tăng tốc GPU, phòng thu phát sóng chuẩn OBS + Virtual Camera 64-bit và nhận diện chữ cục bộ (100% Offline OCR) được xây dựng chuyên sâu cho **Windows 11** trên kiến trúc **Pure Rust Native Iced 0.14 (`crates/mincapture-iced` + `minstudio-ui` v2 Laser Cyan-Indigo `#22D3EE -> #4F46E5 -> #38BDF8`)** kết nối trực tiếp không FFI vào **`crates/mincapture-core`** (không cần WebView2, không cần .NET runtime, truyền khung hình RGBA8 trực tiếp Zero-JPEG ở 60 FPS).

## Kiến trúc Workspace

- `crates/mincapture-core`: Thư viện lõi Rust (WGC/DXGI Capture, `wgpu` DX12 GPU Compositor, WASAPI Audio Mixer + RNNoise/Gate/Compressor/Limiter, PP-OCRv5 ONNX + WinRT Fallback, SQLite FTS5, FFmpeg pipeline/trimmer, DirectShow Shared-Memory Virtual Cam, Native Ed25519 Auto-Updater).
- `crates/mincapture-iced`: **Giao diện chính thức Pure Rust Native Iced 0.14 (`MinCapture.exe`)** — kiến trúc đa cửa sổ `iced::daemon` (Main Studio, Overlay toàn màn hình trong suốt + Kính lúp 8x + Chú thích vector inline, PinWindow nổi luôn ở trên cùng, Recorder HUD ẩn khỏi video quay, Input HUD xuyên chuột), System Tray Win32 và Phím tắt toàn cục `RegisterHotKey`.
- `vcam-filter`: Bộ lọc nguồn DirectShow 64-bit C++ (`mincapture-vcam64.dll`) kèm harness kiểm thử COM `test_vcam_com.exe`.
- `crates/mincapture-ffi`, `native-ui` (Avalonia) & `src-tauri`: Nhánh cũ (đã được thay thế chính thức bởi `crates/mincapture-iced`).

## Tính năng nổi bật

- **Giao diện Windows 11 Native Aurora Liquid Glass (DWM Acrylic)**: Xuyên thấu mượt từ Windows DWM, không WebView2, khởi động tức thì, hỗ trợ song ngữ **Tiếng Việt / English**, **Command Palette (`Ctrl+K`)** và khay hệ thống đầy đủ.
- **Chụp ảnh màn hình thông minh**:
  - Chụp vùng chọn tự do đa màn hình hỗn hợp DPI với **Kính lúp 8x** (zero-allocation), tự động bắt viền cửa sổ (`DWMWA_EXTENDED_FRAME_BOUNDS`), và **8 tay nắm kéo chỉnh lại vùng chọn** sau khi thả chuột.
  - Chụp toàn màn hình (kèm hộp thoại **chọn màn hình đa màn**), hẹn giờ (`0s / 3s / 5s / 10s`), **Chụp cuộn trang dài** tự động ghép ảnh không đường nối.
  - **Lấy mã màu Eyedropper** bấm `C` đổi nhanh `HEX / RGB / HSL / OKLCH` và **Quét mã QR / Barcode offline** (`rxing`).
  - **Ghim ảnh nổi lên màn hình (Pin-to-Screen)** giữ đúng tỉ lệ khi cuộn zoom, chỉnh độ mờ (`Ctrl + Scroll`) và quét **Local OCR** trực tiếp trên ảnh đang ghim.
- **Skia Annotation Studio & Beautify**:
  - Chú thích vector sắc nét: Chọn/Di chuyển/Co giãn/Xóa (`Select`), Mũi tên, Khung, Elip, Đường thẳng, Bút vẽ, Highlight, Đánh số bước `1-2-3`, nhập chữ **đa dòng trực tiếp trên ảnh (Inline Text)**, Cắt ảnh không phá hủy hoàn tác được (`Non-destructive Crop`), Zoom (`Ctrl+Scroll`), Pan (chuột giữa) và Undo/Redo.
  - Bảo mật dữ liệu nhạy cảm đốt cứng vào pixel ảnh thật: **Gaussian Blur** (`SKImageFilter.CreateBlur`), **Pixelate Mosaic**, và **Che đặc (Redact)**.
  - **Beautify Mockup**: 6 phối màu nền gradient, khung cửa sổ **macOS / Windows 11**, tỉ lệ khung hình (`Auto / 16:9 / 4:3 / 1:1`), bóng đổ mềm đa lớp và xuất **RGBA8 trực tiếp sang Rust** không qua trung gian PNG/Base64.
- **OCR Cục bộ 100% Offline & Tìm kiếm SQLite FTS5**:
  - Suy luận trực tiếp bằng **ONNX Runtime (`ort`)** với **PP-OCRv5** (xác thực `manifest.json` + SHA-256, hoặc nhập `.onnx` cục bộ) kèm dự phòng **Windows WinRT OCR**.
  - Lập chỉ mục **SQLite FTS5** tìm kiếm ảnh chụp theo chữ bên trong ảnh (hỗ trợ tiếng Việt không dấu).
- **MinCapture Broadcast Studio & Virtual Camera (chuẩn OBS Studio)**:
  - **7 loại nguồn DX12 GPU**: Màn hình (WGC), Cửa sổ (HWND), Webcam, Hình ảnh/Logo, Văn bản động, Nền Gradient, và Video/GIF Media lặp.
  - **Studio Mode (Preview / Program + T-Bar)**, chuyển cảnh GPU (*Cut*, *Fade*, *Obsidian Wipe*, *Slide Left/Right*, *Zoom*), **Bộ lọc WGSL** (*Chroma Key*, *Color Correction*, *Opacity*, *Corner Radius*, *Border*, *Rotation*, *Flip*).
  - **Bàn trộn âm thanh WASAPI + DSP**: Stereo Peak/RMS VU meters, **RNNoise AI**, *Noise Gate*, *Compressor*, *Limiter*, *Sync Offset (ms)*, Mono downmix, và **Ma trận 4-Track (Track 1–4)**.
  - **Virtual Camera DirectShow 64-bit (`mincapture-vcam64.dll`)** tương thích Zoom / Chrome / Teams / OBS, **Replay Buffer**, **RTMP/RTMPS Livestream** (che ẩn Stream Key), ghi `.mkv` an toàn + tự động Remux `.mp4`, và **Tách cửa sổ đa màn hình**.
- **Quay màn hình nhanh 60 FPS & Video Trimmer**:
  - Thanh HUD ẩn khỏi video (`WDA_EXCLUDEFROMCAPTURE`), Pause/Resume theo phân đoạn `.mkv`, **Webcam PiP** (Tròn / Squircle / Bo góc), **Input HUD** (sóng click chuột + lịch sử phím toàn màn hình), và **Video Trimmer** cắt đoạn xuất **MP4 / GIF 2-Pass / Animated WebP**.

## Khởi chạy & Đóng gói

```powershell
# 1. Biên dịch Virtual Camera DirectShow 64-bit & chạy COM test
powershell -ExecutionPolicy Bypass -File ./scripts/build-vcam.ps1

# 2. Chạy toàn bộ unit test Rust cho Core & Native Iced
cargo test -p mincapture-core -p mincapture-iced

# 3. Khởi chạy trực tiếp MinCapture Pure Rust Native Iced
cargo run -p mincapture-iced

# 4. Build Release & đóng gói bộ cài NSIS Windows 11 (perMachine Admin)
cargo build -p mincapture-iced --release
powershell -ExecutionPolicy Bypass -File ./scripts/build-native-release.ps1
```

## Tự động cập nhật (Native Ed25519 Auto-Updater) & Phát hành

MinCapture tích hợp bộ cập nhật native ngay trong `mincapture-core` đọc manifest `latest-native.json` từ GitHub Releases và xác thực chữ ký **Ed25519 (Minisign)** trước khi khởi chạy bộ cài NSIS (`perMachine`, tự động dừng tiến trình cũ và đăng ký lại `mincapture-vcam64.dll`).

```powershell
# 1. Đồng bộ số phiên bản trên tất cả 7 tệp cấu hình (Cargo, csproj, NSI, Tauri, package.json)
powershell -ExecutionPolicy Bypass -File ./scripts/bump-version.ps1 0.2.0

# 2. Commit & đẩy tag để kích hoạt GitHub Actions (.github/workflows/release.yml)
git add .
git commit -m "chore(release): bump version to v0.2.0"
git tag v0.2.0
git push origin main --tags
```
