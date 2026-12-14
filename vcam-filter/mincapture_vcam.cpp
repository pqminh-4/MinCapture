// MinCapture Virtual Camera — Native 64-bit DirectShow Source Filter COM DLL
// Supports NV12, YUY2, RGB32, and RGB24 across 1080p/720p/540p/480p @ 30 & 60 FPS.
// Compatible with Chrome, Edge, Zoom, Microsoft Teams, Discord, OBS Studio & FFmpeg.

#define NOMINMAX
#include <windows.h>
#include <dshow.h>
#include <ks.h>
#include <ksmedia.h>
#include <dvdmedia.h>
#include <mmsystem.h>

#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <mutex>
#include <new>
#include <thread>
#include <vector>

#include "vcam_shared.h"

#pragma comment(lib, "strmiids.lib")
#pragma comment(lib, "ole32.lib")
#pragma comment(lib, "oleaut32.lib")
#pragma comment(lib, "advapi32.lib")
#pragma comment(lib, "winmm.lib")

// ============================================================================
// Global DLL Refcount & Instance Handle
// ============================================================================

static HMODULE g_hModule = nullptr;
static std::atomic<LONG> g_dllLockCount{ 0 };

struct FormatSpec {
    GUID subtype;
    int width;
    int height;
    int fps;
};

static const FormatSpec g_formats[] = {
    // NV12 (highest priority — preferred by Chromium / Teams / Zoom / WebRTC)
    { MEDIASUBTYPE_NV12,  1920, 1080, 30 },
    { MEDIASUBTYPE_NV12,  1280,  720, 30 },
    { MEDIASUBTYPE_NV12,  1920, 1080, 60 },
    { MEDIASUBTYPE_NV12,  1280,  720, 60 },
    { MEDIASUBTYPE_NV12,   960,  540, 30 },
    { MEDIASUBTYPE_NV12,   640,  480, 30 },
    // YUY2 (universal DirectShow fallback)
    { MEDIASUBTYPE_YUY2,  1920, 1080, 30 },
    { MEDIASUBTYPE_YUY2,  1280,  720, 30 },
    { MEDIASUBTYPE_YUY2,  1920, 1080, 60 },
    { MEDIASUBTYPE_YUY2,  1280,  720, 60 },
    { MEDIASUBTYPE_YUY2,   640,  480, 30 },
    // RGB32 / RGB24 fallback for legacy DirectShow apps
    { MEDIASUBTYPE_RGB32, 1920, 1080, 30 },
    { MEDIASUBTYPE_RGB32, 1280,  720, 30 },
    { MEDIASUBTYPE_RGB24, 1280,  720, 30 },
    { MEDIASUBTYPE_RGB24,  640,  480, 30 },
};

static constexpr int g_formatCount = static_cast<int>(sizeof(g_formats) / sizeof(g_formats[0]));

// ============================================================================
// Media Type Helpers (Zero BaseClasses dependency)
// ============================================================================

static uint32_t FrameSizeForFormat(const GUID& subtype, int width, int height) {
    const uint32_t w = static_cast<uint32_t>(std::abs(width));
    const uint32_t h = static_cast<uint32_t>(std::abs(height));
    if (IsEqualGUID(subtype, MEDIASUBTYPE_NV12)) return w * h * 3u / 2u;
    if (IsEqualGUID(subtype, MEDIASUBTYPE_YUY2)) return w * h * 2u;
    if (IsEqualGUID(subtype, MEDIASUBTYPE_RGB32)) return w * h * 4u;
    if (IsEqualGUID(subtype, MEDIASUBTYPE_RGB24)) return ((w * 3u + 3u) & ~3u) * h;
    return w * h * 4u;
}

static bool IsSupportedSubtype(const GUID& subtype) {
    return IsEqualGUID(subtype, MEDIASUBTYPE_NV12) ||
           IsEqualGUID(subtype, MEDIASUBTYPE_YUY2) ||
           IsEqualGUID(subtype, MEDIASUBTYPE_RGB32) ||
           IsEqualGUID(subtype, MEDIASUBTYPE_RGB24);
}

static void FreeMediaTypeFields(AM_MEDIA_TYPE& mt) {
    if (mt.cbFormat != 0 && mt.pbFormat != nullptr) {
        CoTaskMemFree(mt.pbFormat);
        mt.pbFormat = nullptr;
        mt.cbFormat = 0;
    }
    if (mt.pUnk != nullptr) {
        mt.pUnk->Release();
        mt.pUnk = nullptr;
    }
}

static HRESULT CopyMediaTypeFields(AM_MEDIA_TYPE* dst, const AM_MEDIA_TYPE* src) {
    if (!dst || !src) return E_POINTER;
    *dst = *src;
    dst->pbFormat = nullptr;
    dst->pUnk = nullptr;
    if (src->cbFormat > 0 && src->pbFormat != nullptr) {
        dst->pbFormat = static_cast<BYTE*>(CoTaskMemAlloc(src->cbFormat));
        if (!dst->pbFormat) {
            dst->cbFormat = 0;
            return E_OUTOFMEMORY;
        }
        std::memcpy(dst->pbFormat, src->pbFormat, src->cbFormat);
    }
    if (src->pUnk) {
        src->pUnk->AddRef();
        dst->pUnk = src->pUnk;
    }
    return S_OK;
}

static AM_MEDIA_TYPE* AllocMediaTypeForSpec(const FormatSpec& spec) {
    auto* pmt = static_cast<AM_MEDIA_TYPE*>(CoTaskMemAlloc(sizeof(AM_MEDIA_TYPE)));
    if (!pmt) return nullptr;
    std::memset(pmt, 0, sizeof(AM_MEDIA_TYPE));

    auto* vih = static_cast<VIDEOINFOHEADER*>(CoTaskMemAlloc(sizeof(VIDEOINFOHEADER)));
    if (!vih) {
        CoTaskMemFree(pmt);
        return nullptr;
    }
    std::memset(vih, 0, sizeof(VIDEOINFOHEADER));

    const uint32_t sampleSize = FrameSizeForFormat(spec.subtype, spec.width, spec.height);
    const REFERENCE_TIME avgTime = 10000000LL / std::max(1, spec.fps);

    const uint64_t bitRate64 =
        static_cast<uint64_t>(sampleSize) * 8ULL * static_cast<uint64_t>(spec.fps);
    vih->rcSource = { 0, 0, spec.width, spec.height };
    vih->rcTarget = { 0, 0, spec.width, spec.height };
    vih->dwBitRate = static_cast<DWORD>(std::min<uint64_t>(bitRate64, 0xFFFFFFFFULL));
    vih->AvgTimePerFrame = avgTime;

    vih->bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
    vih->bmiHeader.biWidth = spec.width;
    vih->bmiHeader.biHeight = spec.height;
    vih->bmiHeader.biPlanes = 1;
    vih->bmiHeader.biSizeImage = sampleSize;

    if (IsEqualGUID(spec.subtype, MEDIASUBTYPE_NV12)) {
        vih->bmiHeader.biBitCount = 12;
        vih->bmiHeader.biCompression = MAKEFOURCC('N', 'V', '1', '2');
    } else if (IsEqualGUID(spec.subtype, MEDIASUBTYPE_YUY2)) {
        vih->bmiHeader.biBitCount = 16;
        vih->bmiHeader.biCompression = MAKEFOURCC('Y', 'U', 'Y', '2');
    } else if (IsEqualGUID(spec.subtype, MEDIASUBTYPE_RGB32)) {
        vih->bmiHeader.biBitCount = 32;
        vih->bmiHeader.biCompression = BI_RGB;
    } else {
        vih->bmiHeader.biBitCount = 24;
        vih->bmiHeader.biCompression = BI_RGB;
    }

    pmt->majortype = MEDIATYPE_Video;
    pmt->subtype = spec.subtype;
    pmt->bFixedSizeSamples = TRUE;
    pmt->bTemporalCompression = FALSE;
    pmt->lSampleSize = sampleSize;
    pmt->formattype = FORMAT_VideoInfo;
    pmt->cbFormat = sizeof(VIDEOINFOHEADER);
    pmt->pbFormat = reinterpret_cast<BYTE*>(vih);
    return pmt;
}

static bool ExtractVideoParams(
    const AM_MEDIA_TYPE* pmt,
    GUID& outSubtype,
    int& outWidth,
    int& outHeight,
    bool& outBottomUp,
    REFERENCE_TIME& outAvgTime,
    int* outStridePixels = nullptr,
    bool allowGpuAlignedStride = false
) {
    if (!pmt || !IsEqualGUID(pmt->majortype, MEDIATYPE_Video)) return false;
    if (!IsSupportedSubtype(pmt->subtype)) return false;

    const BITMAPINFOHEADER* bih = nullptr;
    RECT rcTarget{};
    REFERENCE_TIME avgTime = 10000000LL / 30;

    if (IsEqualGUID(pmt->formattype, FORMAT_VideoInfo) &&
        pmt->cbFormat >= sizeof(VIDEOINFOHEADER) && pmt->pbFormat) {
        const auto* vih = reinterpret_cast<const VIDEOINFOHEADER*>(pmt->pbFormat);
        bih = &vih->bmiHeader;
        rcTarget = vih->rcTarget;
        if (vih->AvgTimePerFrame > 0) avgTime = vih->AvgTimePerFrame;
    } else if (IsEqualGUID(pmt->formattype, FORMAT_VideoInfo2) &&
               pmt->cbFormat >= sizeof(VIDEOINFOHEADER2) && pmt->pbFormat) {
        const auto* vih2 = reinterpret_cast<const VIDEOINFOHEADER2*>(pmt->pbFormat);
        bih = &vih2->bmiHeader;
        rcTarget = vih2->rcTarget;
        if (vih2->AvgTimePerFrame > 0) avgTime = vih2->AvgTimePerFrame;
    } else {
        return false;
    }

    const int rawW = std::abs(bih->biWidth);
    const int rawH = bih->biHeight;
    const int h = std::abs(rawH);
    const int targetW = (rcTarget.right > rcTarget.left) ? (rcTarget.right - rcTarget.left) : 0;
    const int displayW = (targetW >= 160 && targetW <= rawW) ? targetW : rawW;
    const int maxStrideW = allowGpuAlignedStride ? 4096 : static_cast<int>(VCAM_MAX_WIDTH);

    if (displayW < 160 || displayW > static_cast<int>(VCAM_MAX_WIDTH) || (displayW & 1) != 0) return false;
    if (rawW < displayW || rawW > maxStrideW || (rawW & 1) != 0) return false;
    if (h < 120 || h > static_cast<int>(VCAM_MAX_HEIGHT) || (h & 1) != 0) return false;

    outSubtype = pmt->subtype;
    outWidth = displayW;
    outHeight = h;
    if (outStridePixels) *outStridePixels = rawW;
    // DirectShow convention: RGB with positive biHeight is bottom-up; YUV is always top-down
    outBottomUp = (IsEqualGUID(pmt->subtype, MEDIASUBTYPE_RGB32) ||
                   IsEqualGUID(pmt->subtype, MEDIASUBTYPE_RGB24)) && (rawH > 0);
    outAvgTime = std::clamp<REFERENCE_TIME>(avgTime, 10000000LL / 120, 10000000LL / 5);
    return true;
}

// ============================================================================
// Obsidian Liquid Cyan Standby Slate Renderer + Fast Color Converters
// ============================================================================

static inline uint8_t ClampU8(int v) {
    return static_cast<uint8_t>(v < 0 ? 0 : (v > 255 ? 255 : v));
}

static inline uint8_t RgbToY(int r, int g, int b) {
    return ClampU8(((66 * r + 129 * g + 25 * b + 128) >> 8) + 16);
}

static inline uint8_t RgbToU(int r, int g, int b) {
    return ClampU8(((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128);
}

static inline uint8_t RgbToV(int r, int g, int b) {
    return ClampU8(((112 * r - 94 * g - 18 * b + 128) >> 8) + 128);
}

static void RenderObsidianStandbyRgba(std::vector<uint8_t>& outRgba, int w, int h, uint64_t tick) {
    outRgba.resize(static_cast<size_t>(w) * static_cast<size_t>(h) * 4u);
    const float cx = w * 0.5f;
    const float cy = h * 0.5f;
    const float minDim = static_cast<float>(std::min(w, h));
    const float badgeR = minDim * 0.22f;
    const float pulse = 0.72f + 0.28f * std::sin(static_cast<float>(tick) * 0.08f);

    for (int y = 0; y < h; ++y) {
        uint8_t* row = outRgba.data() + static_cast<size_t>(y) * static_cast<size_t>(w) * 4u;
        const float dy = static_cast<float>(y) - cy;
        for (int x = 0; x < w; ++x) {
            const float dx = static_cast<float>(x) - cx;
            const float dist = std::sqrt(dx * dx + dy * dy);
            const float radGlow = std::max(0.0f, 1.0f - dist / (minDim * 0.72f));

            // Deep Obsidian base with subtle Cyber Cyan / Sapphire radial aura
            float r = 5.0f + radGlow * 12.0f;
            float g = 8.0f + radGlow * 28.0f;
            float b = 16.0f + radGlow * 54.0f;

            // Center frosted obsidian squircle crest
            const float sx = std::abs(dx) / badgeR;
            const float sy = std::abs(dy) / badgeR;
            const float sq = std::pow(sx, 4.0f) + std::pow(sy, 4.0f);
            if (sq < 1.08f) {
                if (sq > 0.92f) {
                    // Luminous Cyber Cyan specular squircle border
                    r = 34.0f * pulse + 18.0f;
                    g = 211.0f * pulse + 22.0f;
                    b = 238.0f * pulse + 16.0f;
                } else {
                    // Dark glass inner crest
                    r = 10.0f + (1.0f - sy) * 8.0f;
                    g = 17.0f + (1.0f - sy) * 18.0f;
                    b = 30.0f + (1.0f - sy) * 28.0f;

                    // Crisp stylized geometric "M" monogram inside the crest
                    const float nx = dx / (badgeR * 0.62f);
                    const float ny = dy / (badgeR * 0.56f);
                    if (std::abs(nx) <= 1.0f && std::abs(ny) <= 1.0f) {
                        const bool leftStem = (nx >= -1.0f && nx <= -0.66f);
                        const bool rightStem = (nx >= 0.66f && nx <= 1.0f);
                        const float diagDist = std::abs(ny - (2.0f * std::abs(nx) - 1.0f));
                        const bool vArms = (std::abs(nx) <= 0.76f && diagDist <= 0.28f && ny <= 0.45f);
                        if (leftStem || rightStem || vArms) {
                            const float t = (nx + 1.0f) * 0.5f;
                            r = 34.0f + t * 25.0f;
                            g = 211.0f - t * 81.0f;
                            b = 238.0f + t * 8.0f;
                        }
                    }
                }
            }

            // Subtle breathing Cyber Cyan indicator bar beneath the crest
            const float barY = cy + badgeR * 1.48f;
            const float barHalfW = badgeR * (0.55f + 0.15f * pulse);
            if (std::abs(static_cast<float>(y) - barY) <= 2.2f && std::abs(dx) <= barHalfW) {
                r = 34.0f * pulse;
                g = 211.0f * pulse;
                b = 238.0f * pulse;
            }

            row[x * 4 + 0] = ClampU8(static_cast<int>(r));
            row[x * 4 + 1] = ClampU8(static_cast<int>(g));
            row[x * 4 + 2] = ClampU8(static_cast<int>(b));
            row[x * 4 + 3] = 255;
        }
    }
}

static inline uint32_t FrameSizeForFormatWithStride(const GUID& subtype, int stridePixels, int height) {
    const uint32_t s = static_cast<uint32_t>(std::abs(stridePixels));
    const uint32_t h = static_cast<uint32_t>(std::abs(height));
    if (IsEqualGUID(subtype, MEDIASUBTYPE_NV12)) return s * h * 3u / 2u;
    if (IsEqualGUID(subtype, MEDIASUBTYPE_YUY2)) return s * h * 2u;
    if (IsEqualGUID(subtype, MEDIASUBTYPE_RGB32)) return s * h * 4u;
    if (IsEqualGUID(subtype, MEDIASUBTYPE_RGB24)) return ((s * 3u + 3u) & ~3u) * h;
    return s * h * 4u;
}

struct ScaleMapCache {
    int sw = 0;
    int sh = 0;
    int dw = 0;
    int dh = 0;
    bool flipH = false;
    // Letterbox/pillarbox map: -1 indicates Obsidian dark bar outside aspect-fitted content
    std::vector<int> mapX;
    std::vector<int> mapY;

    void Ensure(int srcW, int srcH, int dstW, int dstH, bool mirrorH) {
        if (sw == srcW && sh == srcH && dw == dstW && dh == dstH && flipH == mirrorH &&
            static_cast<int>(mapX.size()) == dstW && static_cast<int>(mapY.size()) == dstH) {
            return;
        }
        sw = srcW;
        sh = srcH;
        dw = dstW;
        dh = dstH;
        flipH = mirrorH;

        const double scale = std::min(
            static_cast<double>(dw) / static_cast<double>(std::max(1, sw)),
            static_cast<double>(dh) / static_cast<double>(std::max(1, sh))
        );
        const double fitW = static_cast<double>(sw) * scale;
        const double fitH = static_cast<double>(sh) * scale;
        const double padX = (static_cast<double>(dw) - fitW) * 0.5;
        const double padY = (static_cast<double>(dh) - fitH) * 0.5;

        mapX.resize(static_cast<size_t>(dw));
        mapY.resize(static_cast<size_t>(dh));
        for (int x = 0; x < dw; ++x) {
            const double lx = (static_cast<double>(x) + 0.5) - padX;
            if (lx < 0.0 || lx >= fitW) {
                mapX[static_cast<size_t>(x)] = -1;
            } else {
                int sx = std::clamp(static_cast<int>(lx / scale), 0, sw - 1);
                if (flipH) sx = (sw - 1) - sx;
                mapX[static_cast<size_t>(x)] = sx;
            }
        }
        for (int y = 0; y < dh; ++y) {
            const double ly = (static_cast<double>(y) + 0.5) - padY;
            if (ly < 0.0 || ly >= fitH) {
                mapY[static_cast<size_t>(y)] = -1;
            } else {
                mapY[static_cast<size_t>(y)] = std::clamp(static_cast<int>(ly / scale), 0, sh - 1);
            }
        }
    }
};

static inline void SampleSrcPixel(const uint8_t* srcRgba, int sw, int sx, int sy, int& r, int& g, int& b) {
    if (sx < 0 || sy < 0) {
        r = 6;
        g = 8;
        b = 14;
        return;
    }
    const uint8_t* p = srcRgba + (static_cast<size_t>(sy) * static_cast<size_t>(sw) + static_cast<size_t>(sx)) * 4u;
    r = p[0];
    g = p[1];
    b = p[2];
}

// Convert top-down RGBA32 source (sw x sh) with aspect-preserving letterbox + horizontal flip
// directly into the negotiated DirectShow format (NV12 / YUY2 / RGB32 / RGB24),
// honoring any downstream renderer stride (`dstStridePixels >= dw`).
static void ConvertRgbaToOutput(
    const uint8_t* srcRgba,
    int sw,
    int sh,
    bool flipH,
    uint8_t* dst,
    const GUID& subtype,
    int dw,
    int dh,
    int dstStridePixels,
    bool bottomUp,
    ScaleMapCache& cache
) {
    const int stridePx = std::max(dw, dstStridePixels);
    cache.Ensure(sw, sh, dw, dh, flipH);
    const int* mapX = cache.mapX.data();
    const int* mapY = cache.mapY.data();

    if (IsEqualGUID(subtype, MEDIASUBTYPE_NV12)) {
        uint8_t* yPlane = dst;
        uint8_t* uvPlane = dst + static_cast<size_t>(stridePx) * static_cast<size_t>(dh);

        for (int y = 0; y < dh; ++y) {
            const int sy = mapY[y];
            uint8_t* yRow = yPlane + static_cast<size_t>(y) * static_cast<size_t>(stridePx);
            for (int x = 0; x < dw; ++x) {
                int r, g, b;
                SampleSrcPixel(srcRgba, sw, mapX[x], sy, r, g, b);
                yRow[x] = RgbToY(r, g, b);
            }
        }
        for (int y = 0; y < dh; y += 2) {
            const int sy0 = mapY[y];
            const int sy1 = mapY[std::min(y + 1, dh - 1)];
            uint8_t* uvRow = uvPlane + static_cast<size_t>(y / 2) * static_cast<size_t>(stridePx);
            for (int x = 0; x < dw; x += 2) {
                const int sx0 = mapX[x];
                const int sx1 = mapX[std::min(x + 1, dw - 1)];
                int r00, g00, b00, r01, g01, b01, r10, g10, b10, r11, g11, b11;
                SampleSrcPixel(srcRgba, sw, sx0, sy0, r00, g00, b00);
                SampleSrcPixel(srcRgba, sw, sx1, sy0, r01, g01, b01);
                SampleSrcPixel(srcRgba, sw, sx0, sy1, r10, g10, b10);
                SampleSrcPixel(srcRgba, sw, sx1, sy1, r11, g11, b11);
                const int r = (r00 + r01 + r10 + r11 + 2) >> 2;
                const int g = (g00 + g01 + g10 + g11 + 2) >> 2;
                const int b = (b00 + b01 + b10 + b11 + 2) >> 2;
                uvRow[x + 0] = RgbToU(r, g, b);
                uvRow[x + 1] = RgbToV(r, g, b);
            }
        }
    } else if (IsEqualGUID(subtype, MEDIASUBTYPE_YUY2)) {
        for (int y = 0; y < dh; ++y) {
            const int sy = mapY[y];
            uint8_t* dRow = dst + static_cast<size_t>(y) * static_cast<size_t>(stridePx) * 2u;
            for (int x = 0; x < dw; x += 2) {
                int r0, g0, b0, r1, g1, b1;
                SampleSrcPixel(srcRgba, sw, mapX[x], sy, r0, g0, b0);
                SampleSrcPixel(srcRgba, sw, mapX[std::min(x + 1, dw - 1)], sy, r1, g1, b1);
                const int rAvg = (r0 + r1 + 1) >> 1;
                const int gAvg = (g0 + g1 + 1) >> 1;
                const int bAvg = (b0 + b1 + 1) >> 1;
                dRow[x * 2 + 0] = RgbToY(r0, g0, b0);
                dRow[x * 2 + 1] = RgbToU(rAvg, gAvg, bAvg);
                dRow[x * 2 + 2] = RgbToY(r1, g1, b1);
                dRow[x * 2 + 3] = RgbToV(rAvg, gAvg, bAvg);
            }
        }
    } else if (IsEqualGUID(subtype, MEDIASUBTYPE_RGB32)) {
        for (int y = 0; y < dh; ++y) {
            const int dy = bottomUp ? (dh - 1 - y) : y;
            const int sy = mapY[y];
            uint8_t* dRow = dst + static_cast<size_t>(dy) * static_cast<size_t>(stridePx) * 4u;
            for (int x = 0; x < dw; ++x) {
                int r, g, b;
                SampleSrcPixel(srcRgba, sw, mapX[x], sy, r, g, b);
                dRow[x * 4 + 0] = static_cast<uint8_t>(b);
                dRow[x * 4 + 1] = static_cast<uint8_t>(g);
                dRow[x * 4 + 2] = static_cast<uint8_t>(r);
                dRow[x * 4 + 3] = 255;
            }
        }
    } else if (IsEqualGUID(subtype, MEDIASUBTYPE_RGB24)) {
        const size_t dstStride = ((static_cast<size_t>(stridePx) * 3u + 3u) & ~3u);
        for (int y = 0; y < dh; ++y) {
            const int dy = bottomUp ? (dh - 1 - y) : y;
            const int sy = mapY[y];
            uint8_t* dRow = dst + static_cast<size_t>(dy) * dstStride;
            for (int x = 0; x < dw; ++x) {
                int r, g, b;
                SampleSrcPixel(srcRgba, sw, mapX[x], sy, r, g, b);
                dRow[x * 3 + 0] = static_cast<uint8_t>(b);
                dRow[x * 3 + 1] = static_cast<uint8_t>(g);
                dRow[x * 3 + 2] = static_cast<uint8_t>(r);
            }
        }
    }
}

// ============================================================================
// Shared Memory Consumer Handle
// ============================================================================

class SharedFrameReader {
public:
    ~SharedFrameReader() { Close(); }

    bool EnsureOpen() {
        if (m_view != nullptr) return true;
        m_mapping = OpenFileMappingW(FILE_MAP_ALL_ACCESS, FALSE, VCAM_SHM_NAME);
        if (!m_mapping) {
            m_mapping = OpenFileMappingW(FILE_MAP_READ, FALSE, VCAM_SHM_NAME);
            m_writable = false;
        } else {
            m_writable = true;
        }
        if (!m_mapping) return false;

        m_view = MapViewOfFile(
            m_mapping,
            m_writable ? FILE_MAP_ALL_ACCESS : FILE_MAP_READ,
            0,
            0,
            VCAM_TOTAL_SHM_BYTES
        );
        if (!m_view) {
            CloseHandle(m_mapping);
            m_mapping = nullptr;
            return false;
        }
        auto* hdr = Header();
        if (hdr->magic != VCAM_MAGIC || hdr->version != VCAM_VERSION) {
            Close();
            return false;
        }
        return true;
    }

    void RegisterClient() {
        if (!m_clientCounted && EnsureOpen() && m_writable) {
            InterlockedIncrement(&Header()->active_clients);
            m_clientCounted = true;
        }
    }

    void UnregisterClient() {
        if (m_clientCounted && m_view && m_writable) {
            LONG val = InterlockedDecrement(&Header()->active_clients);
            if (val < 0) InterlockedExchange(&Header()->active_clients, 0);
            m_clientCounted = false;
        }
    }

    void Close() {
        UnregisterClient();
        if (m_view) {
            UnmapViewOfFile(m_view);
            m_view = nullptr;
        }
        if (m_mapping) {
            CloseHandle(m_mapping);
            m_mapping = nullptr;
        }
        m_writable = false;
    }

    bool ReadLatestFrame(std::vector<uint8_t>& scratchRgba, int& outW, int& outH, bool& outFlipH, uint32_t& outFpsNum) {
        if (!EnsureOpen()) return false;
        if (!m_clientCounted && m_writable) RegisterClient();

        const auto* hdr = Header();
        if (hdr->magic != VCAM_MAGIC || hdr->version != VCAM_VERSION) return false;
        // Read-only acquire load: NEVER uses LOCK CMPXCHG (which faults on FILE_MAP_READ views)
        if (ReadAcquire(&hdr->active) == 0) {
            return false;
        }

        for (int attempt = 0; attempt < 3; ++attempt) {
            const LONG slotIdx = ReadAcquire(&hdr->write_index);
            if (slotIdx < 0 || slotIdx >= static_cast<LONG>(VCAM_SLOTS)) return false;

            const uint32_t seqBefore = static_cast<uint32_t>(
                ReadAcquire(reinterpret_cast<const volatile LONG*>(&hdr->slot_seq[slotIdx]))
            );
            // Odd seqlock means producer is actively writing into this slot
            if ((seqBefore & 1u) != 0u) continue;

            const uint32_t w = static_cast<uint32_t>(
                ReadAcquire(reinterpret_cast<const volatile LONG*>(&hdr->slot_width[slotIdx]))
            );
            const uint32_t h = static_cast<uint32_t>(
                ReadAcquire(reinterpret_cast<const volatile LONG*>(&hdr->slot_height[slotIdx]))
            );
            const uint32_t flip = static_cast<uint32_t>(
                ReadAcquire(reinterpret_cast<const volatile LONG*>(&hdr->slot_flip_h[slotIdx]))
            );
            const uint32_t fpsNum = static_cast<uint32_t>(
                ReadAcquire(reinterpret_cast<const volatile LONG*>(&hdr->fps_num))
            );
            if (w < 16 || h < 16 || w > VCAM_MAX_WIDTH || h > VCAM_MAX_HEIGHT) return false;

            const size_t bytes = static_cast<size_t>(w) * static_cast<size_t>(h) * 4u;
            if (bytes > VCAM_SLOT_BYTES) return false;
            scratchRgba.resize(bytes);
            const uint8_t* slotBase =
                static_cast<const uint8_t*>(m_view) +
                VCAM_HEADER_BYTES +
                static_cast<size_t>(slotIdx) * static_cast<size_t>(VCAM_SLOT_BYTES);
            std::memcpy(scratchRgba.data(), slotBase, bytes);

            MemoryBarrier();
            const uint32_t seqAfter = static_cast<uint32_t>(
                ReadAcquire(reinterpret_cast<const volatile LONG*>(&hdr->slot_seq[slotIdx]))
            );
            if (seqBefore == seqAfter) {
                outW = static_cast<int>(w);
                outH = static_cast<int>(h);
                outFlipH = (flip != 0);
                outFpsNum = fpsNum;
                return true;
            }
        }
        return false;
    }

private:
    VCamSharedHeader* Header() const {
        return static_cast<VCamSharedHeader*>(m_view);
    }

    HANDLE m_mapping = nullptr;
    void* m_view = nullptr;
    bool m_writable = false;
    bool m_clientCounted = false;
};

// ============================================================================
// Forward Declarations
// ============================================================================

class MinCaptureVCamFilter;
class MinCaptureVCamPin;

// ============================================================================
// IEnumMediaTypes Implementation
// ============================================================================

class MediaTypeEnum final : public IEnumMediaTypes {
public:
    explicit MediaTypeEnum(int index = 0) : m_ref(1), m_index(index) {
        g_dllLockCount.fetch_add(1);
    }
    ~MediaTypeEnum() {
        g_dllLockCount.fetch_sub(1);
    }

    STDMETHODIMP QueryInterface(REFIID riid, void** ppv) override {
        if (!ppv) return E_POINTER;
        if (IsEqualIID(riid, IID_IUnknown) || IsEqualIID(riid, IID_IEnumMediaTypes)) {
            *ppv = static_cast<IEnumMediaTypes*>(this);
            AddRef();
            return S_OK;
        }
        *ppv = nullptr;
        return E_NOINTERFACE;
    }

    STDMETHODIMP_(ULONG) AddRef() override { return static_cast<ULONG>(InterlockedIncrement(&m_ref)); }
    STDMETHODIMP_(ULONG) Release() override {
        ULONG r = static_cast<ULONG>(InterlockedDecrement(&m_ref));
        if (r == 0) delete this;
        return r;
    }

    STDMETHODIMP Next(ULONG cMediaTypes, AM_MEDIA_TYPE** ppMediaTypes, ULONG* pcFetched) override {
        if (!ppMediaTypes) return E_POINTER;
        if (cMediaTypes > 1 && !pcFetched) return E_INVALIDARG;
        ULONG fetched = 0;
        while (fetched < cMediaTypes && m_index < g_formatCount) {
            ppMediaTypes[fetched] = AllocMediaTypeForSpec(g_formats[m_index]);
            if (!ppMediaTypes[fetched]) return E_OUTOFMEMORY;
            ++m_index;
            ++fetched;
        }
        if (pcFetched) *pcFetched = fetched;
        return (fetched == cMediaTypes) ? S_OK : S_FALSE;
    }

    STDMETHODIMP Skip(ULONG cMediaTypes) override {
        m_index += static_cast<int>(cMediaTypes);
        return (m_index <= g_formatCount) ? S_OK : S_FALSE;
    }

    STDMETHODIMP Reset() override {
        m_index = 0;
        return S_OK;
    }

    STDMETHODIMP Clone(IEnumMediaTypes** ppEnum) override {
        if (!ppEnum) return E_POINTER;
        *ppEnum = new (std::nothrow) MediaTypeEnum(m_index);
        return *ppEnum ? S_OK : E_OUTOFMEMORY;
    }

private:
    volatile LONG m_ref;
    int m_index;
};

// ============================================================================
// IEnumPins Implementation
// ============================================================================

class PinEnum final : public IEnumPins {
public:
    PinEnum(IPin* pin, int index = 0) : m_ref(1), m_pin(pin), m_index(index) {
        if (m_pin) m_pin->AddRef();
        g_dllLockCount.fetch_add(1);
    }
    ~PinEnum() {
        if (m_pin) m_pin->Release();
        g_dllLockCount.fetch_sub(1);
    }

    STDMETHODIMP QueryInterface(REFIID riid, void** ppv) override {
        if (!ppv) return E_POINTER;
        if (IsEqualIID(riid, IID_IUnknown) || IsEqualIID(riid, IID_IEnumPins)) {
            *ppv = static_cast<IEnumPins*>(this);
            AddRef();
            return S_OK;
        }
        *ppv = nullptr;
        return E_NOINTERFACE;
    }

    STDMETHODIMP_(ULONG) AddRef() override { return static_cast<ULONG>(InterlockedIncrement(&m_ref)); }
    STDMETHODIMP_(ULONG) Release() override {
        ULONG r = static_cast<ULONG>(InterlockedDecrement(&m_ref));
        if (r == 0) delete this;
        return r;
    }

    STDMETHODIMP Next(ULONG cPins, IPin** ppPins, ULONG* pcFetched) override {
        if (!ppPins) return E_POINTER;
        if (cPins > 1 && !pcFetched) return E_INVALIDARG;
        ULONG fetched = 0;
        if (cPins >= 1 && m_index == 0 && m_pin) {
            m_pin->AddRef();
            ppPins[0] = m_pin;
            m_index = 1;
            fetched = 1;
        }
        if (pcFetched) *pcFetched = fetched;
        return (fetched == cPins) ? S_OK : S_FALSE;
    }

    STDMETHODIMP Skip(ULONG cPins) override {
        m_index += static_cast<int>(cPins);
        return (m_index <= 1) ? S_OK : S_FALSE;
    }

    STDMETHODIMP Reset() override {
        m_index = 0;
        return S_OK;
    }

    STDMETHODIMP Clone(IEnumPins** ppEnum) override {
        if (!ppEnum) return E_POINTER;
        *ppEnum = new (std::nothrow) PinEnum(m_pin, m_index);
        return *ppEnum ? S_OK : E_OUTOFMEMORY;
    }

private:
    volatile LONG m_ref;
    IPin* m_pin;
    int m_index;
};

// ============================================================================
// Output Capture Pin (IPin + IAMStreamConfig + IKsPropertySet + IQualityControl)
// ============================================================================

class MinCaptureVCamPin final
    : public IPin,
      public IAMStreamConfig,
      public IKsPropertySet,
      public IQualityControl {
public:
    explicit MinCaptureVCamPin(MinCaptureVCamFilter* filter);
    ~MinCaptureVCamPin();

    // Lifetime management tied to parent filter (standard DirectShow aggregate pattern)
    STDMETHODIMP QueryInterface(REFIID riid, void** ppv) override;
    STDMETHODIMP_(ULONG) AddRef() override;
    STDMETHODIMP_(ULONG) Release() override;

    // IPin
    STDMETHODIMP Connect(IPin* pReceivePin, const AM_MEDIA_TYPE* pmt) override;
    STDMETHODIMP ReceiveConnection(IPin*, const AM_MEDIA_TYPE*) override { return E_UNEXPECTED; }
    STDMETHODIMP Disconnect() override;
    STDMETHODIMP ConnectedTo(IPin** pPin) override;
    STDMETHODIMP ConnectionMediaType(AM_MEDIA_TYPE* pmt) override;
    STDMETHODIMP QueryPinInfo(PIN_INFO* pInfo) override;
    STDMETHODIMP QueryDirection(PIN_DIRECTION* pPinDir) override;
    STDMETHODIMP QueryId(LPWSTR* Id) override;
    STDMETHODIMP QueryAccept(const AM_MEDIA_TYPE* pmt) override;
    STDMETHODIMP EnumMediaTypes(IEnumMediaTypes** ppEnum) override;
    STDMETHODIMP QueryInternalConnections(IPin**, ULONG*) override { return E_NOTIMPL; }
    STDMETHODIMP EndOfStream() override { return S_OK; }
    STDMETHODIMP BeginFlush() override { return S_OK; }
    STDMETHODIMP EndFlush() override { return S_OK; }
    STDMETHODIMP NewSegment(REFERENCE_TIME, REFERENCE_TIME, double) override { return S_OK; }

    // IAMStreamConfig
    STDMETHODIMP SetFormat(AM_MEDIA_TYPE* pmt) override;
    STDMETHODIMP GetFormat(AM_MEDIA_TYPE** ppmt) override;
    STDMETHODIMP GetNumberOfCapabilities(int* piCount, int* piSize) override;
    STDMETHODIMP GetStreamCaps(int iIndex, AM_MEDIA_TYPE** ppmt, BYTE* pSCC) override;

    // IKsPropertySet
    STDMETHODIMP Set(REFGUID, DWORD, LPVOID, DWORD, LPVOID, DWORD) override { return E_NOTIMPL; }
    STDMETHODIMP Get(REFGUID guidPropSet, DWORD dwPropID, LPVOID, DWORD, LPVOID pPropData, DWORD cbPropData, DWORD* pcbReturned) override;
    STDMETHODIMP QuerySupported(REFGUID guidPropSet, DWORD dwPropID, DWORD* pTypeSupport) override;

    // IQualityControl
    STDMETHODIMP Notify(IBaseFilter*, Quality) override { return S_OK; }
    STDMETHODIMP SetSink(IQualityControl*) override { return S_OK; }

    // Streaming lifecycle invoked by Filter
    HRESULT StartStreaming();
    HRESULT StopStreaming(bool decommitAllocator = true);

private:
    HRESULT NegotiateAllocator(IMemInputPin* pMemPin, uint32_t sampleSize);
    void StreamThreadMain();

    MinCaptureVCamFilter* m_filter;
    std::recursive_mutex m_lock;

    IPin* m_connectedPin = nullptr;
    IMemInputPin* m_memInputPin = nullptr;
    IMemAllocator* m_allocator = nullptr;

    AM_MEDIA_TYPE m_currentMt{};
    GUID m_subtype = MEDIASUBTYPE_NV12;
    int m_width = 1920;
    int m_height = 1080;
    bool m_bottomUp = false;
    REFERENCE_TIME m_avgTimePerFrame = 10000000LL / 30;

    std::atomic<bool> m_streaming{ false };
    std::thread m_worker;
};

// ============================================================================
// DirectShow Source Filter (IBaseFilter + IAMFilterMiscFlags + IKsPropertySet)
// ============================================================================

class MinCaptureVCamFilter final
    : public IBaseFilter,
      public IAMFilterMiscFlags,
      public IKsPropertySet {
public:
    MinCaptureVCamFilter() : m_ref(1), m_state(State_Stopped) {
        g_dllLockCount.fetch_add(1);
        m_pin = new (std::nothrow) MinCaptureVCamPin(this);
    }

    ~MinCaptureVCamFilter() {
        // Avoid calling virtual Stop() while m_ref == 0; stop pin worker directly
        if (m_pin) {
            m_pin->StopStreaming(true);
            delete m_pin;
            m_pin = nullptr;
        }
        if (m_clock) {
            m_clock->Release();
            m_clock = nullptr;
        }
        g_dllLockCount.fetch_sub(1);
    }

    bool GetStreamClockTime(REFERENCE_TIME& outStreamTime) {
        IReferenceClock* clk = nullptr;
        REFERENCE_TIME startT = 0;
        {
            std::lock_guard<std::mutex> guard(m_lock);
            clk = m_clock;
            startT = m_startTime;
            if (clk) clk->AddRef();
        }
        if (!clk) return false;
        REFERENCE_TIME now = 0;
        HRESULT hr = clk->GetTime(&now);
        clk->Release();
        if (FAILED(hr)) return false;
        outStreamTime = std::max<REFERENCE_TIME>(0, now - startT);
        return true;
    }

    STDMETHODIMP QueryInterface(REFIID riid, void** ppv) override {
        if (!ppv) return E_POINTER;
        if (IsEqualIID(riid, IID_IUnknown) ||
            IsEqualIID(riid, IID_IPersist) ||
            IsEqualIID(riid, IID_IMediaFilter) ||
            IsEqualIID(riid, IID_IBaseFilter)) {
            *ppv = static_cast<IBaseFilter*>(this);
            AddRef();
            return S_OK;
        }
        if (IsEqualIID(riid, IID_IAMFilterMiscFlags)) {
            *ppv = static_cast<IAMFilterMiscFlags*>(this);
            AddRef();
            return S_OK;
        }
        if (IsEqualIID(riid, IID_IKsPropertySet)) {
            *ppv = static_cast<IKsPropertySet*>(this);
            AddRef();
            return S_OK;
        }
        *ppv = nullptr;
        return E_NOINTERFACE;
    }

    STDMETHODIMP_(ULONG) AddRef() override { return static_cast<ULONG>(InterlockedIncrement(&m_ref)); }
    STDMETHODIMP_(ULONG) Release() override {
        ULONG r = static_cast<ULONG>(InterlockedDecrement(&m_ref));
        if (r == 0) delete this;
        return r;
    }

    // IPersist
    STDMETHODIMP GetClassID(CLSID* pClassID) override {
        if (!pClassID) return E_POINTER;
        *pClassID = CLSID_MinCaptureVirtualCam;
        return S_OK;
    }

    // IMediaFilter
    STDMETHODIMP Stop() override {
        MinCaptureVCamPin* pin = nullptr;
        {
            std::lock_guard<std::mutex> guard(m_lock);
            m_state = State_Stopped;
            pin = m_pin;
        }
        // Release filter lock BEFORE joining worker thread to prevent lock-inversion deadlock
        // if downstream Receive() queries filter state/clock.
        if (pin) pin->StopStreaming(true);
        return S_OK;
    }

    STDMETHODIMP Pause() override {
        MinCaptureVCamPin* pin = nullptr;
        {
            std::lock_guard<std::mutex> guard(m_lock);
            m_state = State_Paused;
            pin = m_pin;
        }
        // Keep allocator committed while paused per DirectShow lifecycle rules
        if (pin) pin->StopStreaming(false);
        return S_OK;
    }

    STDMETHODIMP Run(REFERENCE_TIME tStart) override {
        MinCaptureVCamPin* pin = nullptr;
        {
            std::lock_guard<std::mutex> guard(m_lock);
            m_startTime = tStart;
            m_state = State_Running;
            pin = m_pin;
        }
        if (pin) return pin->StartStreaming();
        return S_OK;
    }

    STDMETHODIMP GetState(DWORD, FILTER_STATE* pState) override {
        if (!pState) return E_POINTER;
        std::lock_guard<std::mutex> guard(m_lock);
        *pState = m_state;
        // CRITICAL for Chromium/WebRTC: live capture sources cannot cue in Paused state
        return (m_state == State_Paused) ? VFW_S_CANT_CUE : S_OK;
    }

    STDMETHODIMP SetSyncSource(IReferenceClock* pClock) override {
        std::lock_guard<std::mutex> guard(m_lock);
        if (m_clock) m_clock->Release();
        m_clock = pClock;
        if (m_clock) m_clock->AddRef();
        return S_OK;
    }

    STDMETHODIMP GetSyncSource(IReferenceClock** ppClock) override {
        if (!ppClock) return E_POINTER;
        std::lock_guard<std::mutex> guard(m_lock);
        *ppClock = m_clock;
        if (m_clock) m_clock->AddRef();
        return S_OK;
    }

    // IBaseFilter
    STDMETHODIMP EnumPins(IEnumPins** ppEnum) override {
        if (!ppEnum) return E_POINTER;
        *ppEnum = new (std::nothrow) PinEnum(m_pin, 0);
        return *ppEnum ? S_OK : E_OUTOFMEMORY;
    }

    STDMETHODIMP FindPin(LPCWSTR Id, IPin** ppPin) override {
        if (!ppPin) return E_POINTER;
        if (Id && wcscmp(Id, L"Capture") == 0) {
            *ppPin = m_pin;
            m_pin->AddRef();
            return S_OK;
        }
        *ppPin = nullptr;
        return VFW_E_NOT_FOUND;
    }

    STDMETHODIMP QueryFilterInfo(FILTER_INFO* pInfo) override {
        if (!pInfo) return E_POINTER;
        std::lock_guard<std::mutex> guard(m_lock);
        wcsncpy_s(pInfo->achName, m_name, _TRUNCATE);
        pInfo->pGraph = m_graph;
        if (m_graph) m_graph->AddRef();
        return S_OK;
    }

    STDMETHODIMP JoinFilterGraph(IFilterGraph* pGraph, LPCWSTR pName) override {
        std::lock_guard<std::mutex> guard(m_lock);
        m_graph = pGraph; // weak ref per DirectShow rules
        if (pName) {
            wcsncpy_s(m_name, pName, _TRUNCATE);
        } else {
            wcsncpy_s(m_name, VCAM_FRIENDLY_NAME, _TRUNCATE);
        }
        return S_OK;
    }

    STDMETHODIMP QueryVendorInfo(LPWSTR* pVendorInfo) override {
        if (!pVendorInfo) return E_POINTER;
        const wchar_t* vendor = L"MinCapture Studio";
        const size_t bytes = (wcslen(vendor) + 1) * sizeof(wchar_t);
        *pVendorInfo = static_cast<LPWSTR>(CoTaskMemAlloc(bytes));
        if (!*pVendorInfo) return E_OUTOFMEMORY;
        std::memcpy(*pVendorInfo, vendor, bytes);
        return S_OK;
    }

    // IAMFilterMiscFlags
    STDMETHODIMP_(ULONG) GetMiscFlags() override {
        return AM_FILTER_MISC_FLAGS_IS_SOURCE;
    }

    // IKsPropertySet (minimal clean response on filter level)
    STDMETHODIMP Set(REFGUID, DWORD, LPVOID, DWORD, LPVOID, DWORD) override {
        return E_PROP_SET_UNSUPPORTED;
    }
    STDMETHODIMP Get(REFGUID, DWORD, LPVOID, DWORD, LPVOID, DWORD, DWORD*) override {
        return E_PROP_SET_UNSUPPORTED;
    }
    STDMETHODIMP QuerySupported(REFGUID, DWORD, DWORD* pTypeSupport) override {
        if (pTypeSupport) *pTypeSupport = 0;
        return E_PROP_SET_UNSUPPORTED;
    }

private:
    volatile LONG m_ref;
    std::mutex m_lock;
    FILTER_STATE m_state;
    REFERENCE_TIME m_startTime = 0;
    IReferenceClock* m_clock = nullptr;
    IFilterGraph* m_graph = nullptr;
    wchar_t m_name[MAX_FILTER_NAME] = L"MinCapture Virtual Camera";
    MinCaptureVCamPin* m_pin = nullptr;
};

// ============================================================================
// MinCaptureVCamPin Method Implementations
// ============================================================================

MinCaptureVCamPin::MinCaptureVCamPin(MinCaptureVCamFilter* filter) : m_filter(filter) {
    AM_MEDIA_TYPE* defMt = AllocMediaTypeForSpec(g_formats[0]);
    if (defMt) {
        m_currentMt = *defMt;
        CoTaskMemFree(defMt);
        ExtractVideoParams(&m_currentMt, m_subtype, m_width, m_height, m_bottomUp, m_avgTimePerFrame);
    }
}

MinCaptureVCamPin::~MinCaptureVCamPin() {
    StopStreaming();
    Disconnect();
    FreeMediaTypeFields(m_currentMt);
}

STDMETHODIMP MinCaptureVCamPin::QueryInterface(REFIID riid, void** ppv) {
    if (!ppv) return E_POINTER;
    if (IsEqualIID(riid, IID_IUnknown) || IsEqualIID(riid, IID_IPin)) {
        *ppv = static_cast<IPin*>(this);
        AddRef();
        return S_OK;
    }
    if (IsEqualIID(riid, IID_IAMStreamConfig)) {
        *ppv = static_cast<IAMStreamConfig*>(this);
        AddRef();
        return S_OK;
    }
    if (IsEqualIID(riid, IID_IKsPropertySet)) {
        *ppv = static_cast<IKsPropertySet*>(this);
        AddRef();
        return S_OK;
    }
    if (IsEqualIID(riid, IID_IQualityControl)) {
        *ppv = static_cast<IQualityControl*>(this);
        AddRef();
        return S_OK;
    }
    *ppv = nullptr;
    return E_NOINTERFACE;
}

STDMETHODIMP_(ULONG) MinCaptureVCamPin::AddRef() { return m_filter->AddRef(); }
STDMETHODIMP_(ULONG) MinCaptureVCamPin::Release() { return m_filter->Release(); }

STDMETHODIMP MinCaptureVCamPin::Connect(IPin* pReceivePin, const AM_MEDIA_TYPE* pmt) {
    if (!pReceivePin) return E_POINTER;
    std::lock_guard<std::recursive_mutex> guard(m_lock);
    if (m_connectedPin) return VFW_E_ALREADY_CONNECTED;

    auto tryFormat = [&](const AM_MEDIA_TYPE* candidate) -> HRESULT {
        GUID sub{};
        int w = 0, h = 0;
        bool bu = false;
        REFERENCE_TIME avgT = 0;
        if (!ExtractVideoParams(candidate, sub, w, h, bu, avgT)) {
            return VFW_E_TYPE_NOT_ACCEPTED;
        }
        HRESULT hr = pReceivePin->ReceiveConnection(this, candidate);
        if (FAILED(hr)) return hr;

        IMemInputPin* memPin = nullptr;
        hr = pReceivePin->QueryInterface(IID_IMemInputPin, reinterpret_cast<void**>(&memPin));
        if (FAILED(hr) || !memPin) {
            pReceivePin->Disconnect();
            return VFW_E_NO_TRANSPORT;
        }

        const uint32_t sampleSize = FrameSizeForFormat(sub, w, h);
        hr = NegotiateAllocator(memPin, sampleSize);
        if (FAILED(hr)) {
            memPin->Release();
            pReceivePin->Disconnect();
            return hr;
        }

        if (candidate != &m_currentMt) {
            FreeMediaTypeFields(m_currentMt);
            HRESULT copyHr = CopyMediaTypeFields(&m_currentMt, candidate);
            if (FAILED(copyHr)) {
                if (m_allocator) {
                    m_allocator->Release();
                    m_allocator = nullptr;
                }
                memPin->Release();
                pReceivePin->Disconnect();
                return copyHr;
            }
        }
        m_subtype = sub;
        m_width = w;
        m_height = h;
        m_bottomUp = bu;
        m_avgTimePerFrame = avgT;

        m_connectedPin = pReceivePin;
        m_connectedPin->AddRef();
        m_memInputPin = memPin; // owns ref
        return S_OK;
    };

    // 1. If caller explicitly requested a concrete media type
    if (pmt && !IsEqualGUID(pmt->majortype, GUID_NULL) &&
        !IsEqualGUID(pmt->subtype, GUID_NULL) &&
        !IsEqualGUID(pmt->formattype, GUID_NULL)) {
        return tryFormat(pmt);
    }

    // 2. Try currently configured format (e.g. set via IAMStreamConfig::SetFormat)
    if (m_currentMt.pbFormat) {
        bool matchesPartial = true;
        if (pmt && !IsEqualGUID(pmt->subtype, GUID_NULL) &&
            !IsEqualGUID(pmt->subtype, m_currentMt.subtype)) {
            matchesPartial = false;
        }
        if (matchesPartial && SUCCEEDED(tryFormat(&m_currentMt))) {
            return S_OK;
        }
    }

    // 3. Fall back through all supported presets (NV12 -> YUY2 -> RGB32 -> RGB24)
    for (int i = 0; i < g_formatCount; ++i) {
        if (pmt && !IsEqualGUID(pmt->subtype, GUID_NULL) &&
            !IsEqualGUID(pmt->subtype, g_formats[i].subtype)) {
            continue;
        }
        AM_MEDIA_TYPE* candidate = AllocMediaTypeForSpec(g_formats[i]);
        if (!candidate) continue;
        HRESULT hr = tryFormat(candidate);
        FreeMediaTypeFields(*candidate);
        CoTaskMemFree(candidate);
        if (SUCCEEDED(hr)) return S_OK;
    }

    return VFW_E_NO_ACCEPTABLE_TYPES;
}

HRESULT MinCaptureVCamPin::NegotiateAllocator(IMemInputPin* pMemPin, uint32_t sampleSize) {
    if (m_allocator) {
        m_allocator->Release();
        m_allocator = nullptr;
    }

    IMemAllocator* pAlloc = nullptr;
    HRESULT hr = pMemPin->GetAllocator(&pAlloc);
    if (FAILED(hr) || !pAlloc) {
        hr = CoCreateInstance(
            CLSID_MemoryAllocator,
            nullptr,
            CLSCTX_INPROC_SERVER,
            IID_IMemAllocator,
            reinterpret_cast<void**>(&pAlloc)
        );
        if (FAILED(hr) || !pAlloc) return hr;
    }

    ALLOCATOR_PROPERTIES req{};
    pMemPin->GetAllocatorRequirements(&req);
    req.cBuffers = std::max<long>(req.cBuffers, 3);
    req.cbBuffer = std::max<long>(req.cbBuffer, static_cast<long>(sampleSize));
    req.cbAlign = std::max<long>(req.cbAlign, 16);

    ALLOCATOR_PROPERTIES actual{};
    hr = pAlloc->SetProperties(&req, &actual);
    if (FAILED(hr) || actual.cbBuffer < static_cast<long>(sampleSize)) {
        pAlloc->Release();
        return FAILED(hr) ? hr : E_FAIL;
    }

    hr = pMemPin->NotifyAllocator(pAlloc, FALSE);
    if (FAILED(hr)) {
        pAlloc->Release();
        return hr;
    }

    m_allocator = pAlloc;
    return S_OK;
}

STDMETHODIMP MinCaptureVCamPin::Disconnect() {
    StopStreaming();
    std::lock_guard<std::recursive_mutex> guard(m_lock);
    if (m_allocator) {
        m_allocator->Decommit();
        m_allocator->Release();
        m_allocator = nullptr;
    }
    if (m_memInputPin) {
        m_memInputPin->Release();
        m_memInputPin = nullptr;
    }
    if (m_connectedPin) {
        m_connectedPin->Release();
        m_connectedPin = nullptr;
    }
    return S_OK;
}

STDMETHODIMP MinCaptureVCamPin::ConnectedTo(IPin** pPin) {
    if (!pPin) return E_POINTER;
    std::lock_guard<std::recursive_mutex> guard(m_lock);
    if (!m_connectedPin) {
        *pPin = nullptr;
        return VFW_E_NOT_CONNECTED;
    }
    *pPin = m_connectedPin;
    m_connectedPin->AddRef();
    return S_OK;
}

STDMETHODIMP MinCaptureVCamPin::ConnectionMediaType(AM_MEDIA_TYPE* pmt) {
    if (!pmt) return E_POINTER;
    std::lock_guard<std::recursive_mutex> guard(m_lock);
    if (!m_connectedPin) return VFW_E_NOT_CONNECTED;
    return CopyMediaTypeFields(pmt, &m_currentMt);
}

STDMETHODIMP MinCaptureVCamPin::QueryPinInfo(PIN_INFO* pInfo) {
    if (!pInfo) return E_POINTER;
    pInfo->pFilter = m_filter;
    m_filter->AddRef();
    pInfo->dir = PINDIR_OUTPUT;
    wcsncpy_s(pInfo->achName, L"Capture", _TRUNCATE);
    return S_OK;
}

STDMETHODIMP MinCaptureVCamPin::QueryDirection(PIN_DIRECTION* pPinDir) {
    if (!pPinDir) return E_POINTER;
    *pPinDir = PINDIR_OUTPUT;
    return S_OK;
}

STDMETHODIMP MinCaptureVCamPin::QueryId(LPWSTR* Id) {
    if (!Id) return E_POINTER;
    const wchar_t* name = L"Capture";
    const size_t bytes = (wcslen(name) + 1) * sizeof(wchar_t);
    *Id = static_cast<LPWSTR>(CoTaskMemAlloc(bytes));
    if (!*Id) return E_OUTOFMEMORY;
    std::memcpy(*Id, name, bytes);
    return S_OK;
}

STDMETHODIMP MinCaptureVCamPin::QueryAccept(const AM_MEDIA_TYPE* pmt) {
    GUID sub{};
    int w = 0, h = 0;
    bool bu = false;
    REFERENCE_TIME avgT = 0;
    return ExtractVideoParams(pmt, sub, w, h, bu, avgT) ? S_OK : S_FALSE;
}

STDMETHODIMP MinCaptureVCamPin::EnumMediaTypes(IEnumMediaTypes** ppEnum) {
    if (!ppEnum) return E_POINTER;
    *ppEnum = new (std::nothrow) MediaTypeEnum(0);
    return *ppEnum ? S_OK : E_OUTOFMEMORY;
}

STDMETHODIMP MinCaptureVCamPin::SetFormat(AM_MEDIA_TYPE* pmt) {
    if (!pmt) return E_POINTER;
    std::lock_guard<std::recursive_mutex> guard(m_lock);
    if (m_streaming.load()) return VFW_E_NOT_STOPPED;

    GUID sub{};
    int w = 0, h = 0;
    bool bu = false;
    REFERENCE_TIME avgT = 0;
    if (!ExtractVideoParams(pmt, sub, w, h, bu, avgT)) {
        return VFW_E_INVALIDMEDIATYPE;
    }

    if (m_connectedPin) {
        if (m_connectedPin->QueryAccept(pmt) != S_OK) {
            return VFW_E_TYPE_NOT_ACCEPTED;
        }
        if (m_memInputPin) {
            const uint32_t sampleSize = FrameSizeForFormat(sub, w, h);
            HRESULT allocHr = NegotiateAllocator(m_memInputPin, sampleSize);
            if (FAILED(allocHr)) return allocHr;
        }
    }

    if (pmt != &m_currentMt) {
        AM_MEDIA_TYPE tmp{};
        HRESULT hr = CopyMediaTypeFields(&tmp, pmt);
        if (FAILED(hr)) return hr;
        FreeMediaTypeFields(m_currentMt);
        m_currentMt = tmp;
    }

    m_subtype = sub;
    m_width = w;
    m_height = h;
    m_bottomUp = bu;
    m_avgTimePerFrame = avgT;
    return S_OK;
}

STDMETHODIMP MinCaptureVCamPin::GetFormat(AM_MEDIA_TYPE** ppmt) {
    if (!ppmt) return E_POINTER;
    std::lock_guard<std::recursive_mutex> guard(m_lock);
    auto* mt = static_cast<AM_MEDIA_TYPE*>(CoTaskMemAlloc(sizeof(AM_MEDIA_TYPE)));
    if (!mt) return E_OUTOFMEMORY;
    std::memset(mt, 0, sizeof(AM_MEDIA_TYPE));
    HRESULT hr = CopyMediaTypeFields(mt, &m_currentMt);
    if (FAILED(hr)) {
        CoTaskMemFree(mt);
        return hr;
    }
    *ppmt = mt;
    return S_OK;
}

STDMETHODIMP MinCaptureVCamPin::GetNumberOfCapabilities(int* piCount, int* piSize) {
    if (!piCount || !piSize) return E_POINTER;
    *piCount = g_formatCount;
    *piSize = sizeof(VIDEO_STREAM_CONFIG_CAPS);
    return S_OK;
}

STDMETHODIMP MinCaptureVCamPin::GetStreamCaps(int iIndex, AM_MEDIA_TYPE** ppmt, BYTE* pSCC) {
    if (!ppmt || !pSCC) return E_POINTER;
    if (iIndex < 0 || iIndex >= g_formatCount) return S_FALSE;

    const FormatSpec& spec = g_formats[iIndex];
    *ppmt = AllocMediaTypeForSpec(spec);
    if (!*ppmt) return E_OUTOFMEMORY;

    auto* scc = reinterpret_cast<VIDEO_STREAM_CONFIG_CAPS*>(pSCC);
    std::memset(scc, 0, sizeof(VIDEO_STREAM_CONFIG_CAPS));
    scc->guid = FORMAT_VideoInfo;
    scc->VideoStandard = AnalogVideo_None;
    scc->InputSize = { spec.width, spec.height };
    scc->MinCroppingSize = { spec.width, spec.height };
    scc->MaxCroppingSize = { spec.width, spec.height };
    scc->CropGranularityX = 2;
    scc->CropGranularityY = 2;
    scc->CropAlignX = 1;
    scc->CropAlignY = 1;
    scc->MinOutputSize = { spec.width, spec.height };
    scc->MaxOutputSize = { spec.width, spec.height };
    scc->OutputGranularityX = 2;
    scc->OutputGranularityY = 2;
    scc->MinFrameInterval = 10000000LL / 60;
    scc->MaxFrameInterval = 10000000LL / 15;
    const uint32_t frameBytes = FrameSizeForFormat(spec.subtype, spec.width, spec.height);
    const uint64_t minBps = static_cast<uint64_t>(frameBytes) * 8ULL * 15ULL;
    const uint64_t maxBps = static_cast<uint64_t>(frameBytes) * 8ULL * 60ULL;
    scc->MinBitsPerSecond = static_cast<LONG>(std::min<uint64_t>(minBps, static_cast<uint64_t>(LONG_MAX)));
    scc->MaxBitsPerSecond = static_cast<LONG>(std::min<uint64_t>(maxBps, static_cast<uint64_t>(LONG_MAX)));
    return S_OK;
}

STDMETHODIMP MinCaptureVCamPin::Get(
    REFGUID guidPropSet,
    DWORD dwPropID,
    LPVOID,
    DWORD,
    LPVOID pPropData,
    DWORD cbPropData,
    DWORD* pcbReturned
) {
    if (!IsEqualGUID(guidPropSet, AMPROPSETID_Pin)) return E_PROP_SET_UNSUPPORTED;
    if (dwPropID != AMPROPERTY_PIN_CATEGORY) return E_PROP_ID_UNSUPPORTED;
    if (pcbReturned) *pcbReturned = sizeof(GUID);
    if (!pPropData) return S_OK;
    if (cbPropData < sizeof(GUID)) return E_UNEXPECTED;
    *static_cast<GUID*>(pPropData) = PIN_CATEGORY_CAPTURE;
    return S_OK;
}

STDMETHODIMP MinCaptureVCamPin::QuerySupported(REFGUID guidPropSet, DWORD dwPropID, DWORD* pTypeSupport) {
    if (!IsEqualGUID(guidPropSet, AMPROPSETID_Pin)) return E_PROP_SET_UNSUPPORTED;
    if (dwPropID != AMPROPERTY_PIN_CATEGORY) return E_PROP_ID_UNSUPPORTED;
    if (pTypeSupport) *pTypeSupport = KSPROPERTY_SUPPORT_GET;
    return S_OK;
}

HRESULT MinCaptureVCamPin::StartStreaming() {
    std::lock_guard<std::recursive_mutex> guard(m_lock);
    if (!m_connectedPin || !m_memInputPin || !m_allocator) return S_OK;
    if (m_streaming.load()) return S_OK;

    HRESULT hr = m_allocator->Commit();
    if (FAILED(hr)) return hr;

    m_streaming.store(true);
    m_worker = std::thread([this]() { StreamThreadMain(); });
    return S_OK;
}

HRESULT MinCaptureVCamPin::StopStreaming(bool decommitAllocator) {
    m_streaming.store(false);
    IPin* peer = nullptr;
    IMemAllocator* alloc = nullptr;
    {
        std::lock_guard<std::recursive_mutex> guard(m_lock);
        peer = m_connectedPin;
        alloc = m_allocator;
        if (peer) peer->AddRef();
        if (alloc) alloc->AddRef();
    }
    // Flush downstream BEFORE joining worker thread so any blocked Receive() unblocks cleanly
    if (peer) peer->BeginFlush();
    if (decommitAllocator && alloc) {
        alloc->Decommit();
    }
    if (m_worker.joinable()) {
        m_worker.join();
    }
    if (peer) {
        peer->EndFlush();
        peer->Release();
    }
    if (alloc) alloc->Release();
    return S_OK;
}

void MinCaptureVCamPin::StreamThreadMain() {
    const HRESULT coHr = CoInitializeEx(nullptr, COINIT_MULTITHREADED);
    timeBeginPeriod(1);

    IMemAllocator* allocator = nullptr;
    IMemInputPin* memPin = nullptr;
    GUID subtype{};
    int width = 1280;
    int height = 720;
    bool bottomUp = false;
    REFERENCE_TIME avgTime = 10000000LL / 30;
    {
        std::lock_guard<std::recursive_mutex> guard(m_lock);
        allocator = m_allocator;
        memPin = m_memInputPin;
        if (allocator) allocator->AddRef();
        if (memPin) memPin->AddRef();
        subtype = m_subtype;
        width = m_width;
        height = m_height;
        bottomUp = m_bottomUp;
        avgTime = m_avgTimePerFrame;
    }

    int dstStridePixels = width;
    uint32_t frameBytes = FrameSizeForFormatWithStride(subtype, dstStridePixels, height);
    SharedFrameReader reader;
    reader.RegisterClient();

    std::vector<uint8_t> liveRgba;
    std::vector<uint8_t> standbyRgba;
    int standbyW = 0;
    int standbyH = 0;
    ScaleMapCache scaleCache;

    LARGE_INTEGER freq{};
    LARGE_INTEGER nextDeadline{};
    QueryPerformanceFrequency(&freq);
    QueryPerformanceCounter(&nextDeadline);
    REFERENCE_TIME activeAvgTime = avgTime;
    REFERENCE_TIME currentStreamTime = 0;

    LONGLONG frameIdx = 0;
    while (m_streaming.load() && allocator && memPin) {
        IMediaSample* sample = nullptr;
        HRESULT hr = allocator->GetBuffer(&sample, nullptr, nullptr, 0);
        if (FAILED(hr) || !sample) {
            if (!m_streaming.load()) break;
            Sleep(5);
            continue;
        }

        // Honor downstream renderer dynamic format / GPU-aligned stride updates (e.g. EVR 1080p NV12 pitch=2048)
        AM_MEDIA_TYPE* pDynamicMt = nullptr;
        if (sample->GetMediaType(&pDynamicMt) == S_OK && pDynamicMt) {
            GUID newSub{};
            int newW = 0, newH = 0, newStride = 0;
            bool newBu = false;
            REFERENCE_TIME newAvg = 0;
            if (ExtractVideoParams(pDynamicMt, newSub, newW, newH, newBu, newAvg, &newStride, true)) {
                subtype = newSub;
                width = newW;
                dstStridePixels = std::max(width, newStride);
                height = newH;
                bottomUp = newBu;
                frameBytes = FrameSizeForFormatWithStride(subtype, dstStridePixels, height);
            }
            FreeMediaTypeFields(*pDynamicMt);
            CoTaskMemFree(pDynamicMt);
        }

        BYTE* dstBuf = nullptr;
        const long bufCap = sample->GetSize();
        if (SUCCEEDED(sample->GetPointer(&dstBuf)) && dstBuf &&
            bufCap >= static_cast<long>(frameBytes)) {
            int sw = 0, sh = 0;
            bool flipH = false;
            uint32_t producerFps = 0;
            if (reader.ReadLatestFrame(liveRgba, sw, sh, flipH, producerFps)) {
                if (producerFps >= 15 && producerFps <= 60) {
                    const REFERENCE_TIME producerInterval = 10000000LL / static_cast<REFERENCE_TIME>(producerFps);
                    activeAvgTime = std::max(avgTime, producerInterval);
                } else {
                    activeAvgTime = avgTime;
                }
                ConvertRgbaToOutput(
                    liveRgba.data(), sw, sh, flipH,
                    dstBuf, subtype, width, height, dstStridePixels, bottomUp, scaleCache
                );
            } else {
                activeAvgTime = avgTime;
                if (standbyRgba.empty() || standbyW != width || standbyH != height) {
                    RenderObsidianStandbyRgba(standbyRgba, width, height, 0);
                    standbyW = width;
                    standbyH = height;
                }
                ConvertRgbaToOutput(
                    standbyRgba.data(), width, height, false,
                    dstBuf, subtype, width, height, dstStridePixels, bottomUp, scaleCache
                );
            }

            // Use graph IReferenceClock when available so DirectShow renderers never drift or drop frames
            REFERENCE_TIME rtStart = currentStreamTime;
            REFERENCE_TIME clockStreamTime = 0;
            if (m_filter && m_filter->GetStreamClockTime(clockStreamTime)) {
                rtStart = std::max(clockStreamTime, currentStreamTime);
            }
            REFERENCE_TIME rtStop = rtStart + activeAvgTime;
            currentStreamTime = rtStop;
            LONGLONG nextFrameIdx = frameIdx + 1;
            sample->SetTime(&rtStart, &rtStop);
            sample->SetMediaTime(&frameIdx, &nextFrameIdx);
            sample->SetSyncPoint(TRUE);
            sample->SetPreroll(FALSE);
            sample->SetDiscontinuity(frameIdx == 0 ? TRUE : FALSE);
            sample->SetActualDataLength(static_cast<long>(frameBytes));

            hr = memPin->Receive(sample);
            sample->Release();
            if (hr != S_OK) {
                break;
            }
            ++frameIdx;
        } else {
            sample->Release();
        }

        const double intervalTicks =
            (static_cast<double>(activeAvgTime) / 10000000.0) * static_cast<double>(freq.QuadPart);
        nextDeadline.QuadPart += static_cast<LONGLONG>(intervalTicks);
        LARGE_INTEGER now{};
        QueryPerformanceCounter(&now);
        const double remainMs =
            static_cast<double>(nextDeadline.QuadPart - now.QuadPart) * 1000.0 /
            static_cast<double>(freq.QuadPart);
        if (remainMs > 2.0) {
            Sleep(static_cast<DWORD>(remainMs - 1.0));
        } else if (remainMs < -200.0) {
            // Re-sync clock if system slept or stalled
            QueryPerformanceCounter(&nextDeadline);
        }
    }

    reader.Close();
    if (memPin) memPin->Release();
    if (allocator) allocator->Release();
    timeEndPeriod(1);
    if (SUCCEEDED(coHr)) CoUninitialize();
}

// ============================================================================
// COM Class Factory & DLL Entry Points
// ============================================================================

class MinCaptureVCamFactory final : public IClassFactory {
public:
    MinCaptureVCamFactory() : m_ref(1) { g_dllLockCount.fetch_add(1); }
    ~MinCaptureVCamFactory() { g_dllLockCount.fetch_sub(1); }

    STDMETHODIMP QueryInterface(REFIID riid, void** ppv) override {
        if (!ppv) return E_POINTER;
        if (IsEqualIID(riid, IID_IUnknown) || IsEqualIID(riid, IID_IClassFactory)) {
            *ppv = static_cast<IClassFactory*>(this);
            AddRef();
            return S_OK;
        }
        *ppv = nullptr;
        return E_NOINTERFACE;
    }

    STDMETHODIMP_(ULONG) AddRef() override { return static_cast<ULONG>(InterlockedIncrement(&m_ref)); }
    STDMETHODIMP_(ULONG) Release() override {
        ULONG r = static_cast<ULONG>(InterlockedDecrement(&m_ref));
        if (r == 0) delete this;
        return r;
    }

    STDMETHODIMP CreateInstance(IUnknown* pUnkOuter, REFIID riid, void** ppv) override {
        if (!ppv) return E_POINTER;
        *ppv = nullptr;
        if (pUnkOuter) return CLASS_E_NOAGGREGATION;
        auto* filter = new (std::nothrow) MinCaptureVCamFilter();
        if (!filter) return E_OUTOFMEMORY;
        HRESULT hr = filter->QueryInterface(riid, ppv);
        filter->Release();
        return hr;
    }

    STDMETHODIMP LockServer(BOOL fLock) override {
        if (fLock) g_dllLockCount.fetch_add(1);
        else g_dllLockCount.fetch_sub(1);
        return S_OK;
    }

private:
    volatile LONG m_ref;
};

BOOL APIENTRY DllMain(HMODULE hModule, DWORD reason, LPVOID) {
    if (reason == DLL_PROCESS_ATTACH) {
        g_hModule = hModule;
        DisableThreadLibraryCalls(hModule);
    }
    return TRUE;
}

STDAPI DllCanUnloadNow() {
    return (g_dllLockCount.load() == 0) ? S_OK : S_FALSE;
}

STDAPI DllGetClassObject(REFCLSID rclsid, REFIID riid, LPVOID* ppv) {
    if (!ppv) return E_POINTER;
    *ppv = nullptr;
    if (!IsEqualCLSID(rclsid, CLSID_MinCaptureVirtualCam)) {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    auto* factory = new (std::nothrow) MinCaptureVCamFactory();
    if (!factory) return E_OUTOFMEMORY;
    HRESULT hr = factory->QueryInterface(riid, ppv);
    factory->Release();
    return hr;
}

static HRESULT SetRegString(HKEY root, const wchar_t* subKey, const wchar_t* valName, const wchar_t* data) {
    HKEY hKey = nullptr;
    LONG rc = RegCreateKeyExW(root, subKey, 0, nullptr, 0, KEY_WRITE, nullptr, &hKey, nullptr);
    if (rc != ERROR_SUCCESS) return HRESULT_FROM_WIN32(rc);
    const DWORD bytes = static_cast<DWORD>((wcslen(data) + 1) * sizeof(wchar_t));
    rc = RegSetValueExW(hKey, valName, 0, REG_SZ, reinterpret_cast<const BYTE*>(data), bytes);
    RegCloseKey(hKey);
    return HRESULT_FROM_WIN32(rc);
}

STDAPI DllRegisterServer() {
    wchar_t modulePath[4096] = {};
    const DWORD pathLen = GetModuleFileNameW(g_hModule, modulePath, static_cast<DWORD>(sizeof(modulePath) / sizeof(modulePath[0])));
    if (pathLen == 0 || pathLen >= static_cast<DWORD>(sizeof(modulePath) / sizeof(modulePath[0]))) {
        return HRESULT_FROM_WIN32(GetLastError());
    }

    wchar_t clsidKey[256] = {};
    wchar_t inprocKey[256] = {};
    swprintf_s(clsidKey, L"SOFTWARE\\Classes\\CLSID\\%s", VCAM_CLSID_STR);
    swprintf_s(inprocKey, L"SOFTWARE\\Classes\\CLSID\\%s\\InprocServer32", VCAM_CLSID_STR);

    HRESULT hr = SetRegString(HKEY_LOCAL_MACHINE, clsidKey, nullptr, VCAM_FRIENDLY_NAME);
    if (FAILED(hr)) return hr;
    hr = SetRegString(HKEY_LOCAL_MACHINE, inprocKey, nullptr, modulePath);
    if (FAILED(hr)) return hr;
    hr = SetRegString(HKEY_LOCAL_MACHINE, inprocKey, L"ThreadingModel", L"Both");
    if (FAILED(hr)) return hr;

    const HRESULT coHr = CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
    IFilterMapper2* mapper = nullptr;
    hr = CoCreateInstance(
        CLSID_FilterMapper2,
        nullptr,
        CLSCTX_INPROC_SERVER,
        IID_IFilterMapper2,
        reinterpret_cast<void**>(&mapper)
    );
    if (SUCCEEDED(hr) && mapper) {
        const REGPINTYPES pinTypes[] = {
            { &MEDIATYPE_Video, &MEDIASUBTYPE_NV12 },
            { &MEDIATYPE_Video, &MEDIASUBTYPE_YUY2 },
            { &MEDIATYPE_Video, &MEDIASUBTYPE_RGB32 },
            { &MEDIATYPE_Video, &MEDIASUBTYPE_RGB24 },
        };
        const REGFILTERPINS2 pinReg = {
            REG_PINFLAG_B_OUTPUT,
            1,
            static_cast<UINT>(sizeof(pinTypes) / sizeof(pinTypes[0])),
            pinTypes,
            0,
            nullptr,
            &PIN_CATEGORY_CAPTURE
        };
        REGFILTER2 rf2{};
        rf2.dwVersion = 2;
        rf2.dwMerit = MERIT_DO_NOT_USE;
        rf2.cPins2 = 1;
        rf2.rgPins2 = &pinReg;

        hr = mapper->RegisterFilter(
            CLSID_MinCaptureVirtualCam,
            VCAM_FRIENDLY_NAME,
            nullptr,
            &CLSID_VideoInputDeviceCategory,
            VCAM_CLSID_STR,
            &rf2
        );
        mapper->Release();
    }

    if (SUCCEEDED(coHr)) CoUninitialize();
    return hr;
}

STDAPI DllUnregisterServer() {
    const HRESULT coHr = CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
    IFilterMapper2* mapper = nullptr;
    if (SUCCEEDED(CoCreateInstance(
            CLSID_FilterMapper2,
            nullptr,
            CLSCTX_INPROC_SERVER,
            IID_IFilterMapper2,
            reinterpret_cast<void**>(&mapper))) &&
        mapper) {
        mapper->UnregisterFilter(
            &CLSID_VideoInputDeviceCategory,
            VCAM_CLSID_STR,
            CLSID_MinCaptureVirtualCam
        );
        mapper->Release();
    }
    if (SUCCEEDED(coHr)) CoUninitialize();

    wchar_t clsidKey[256] = {};
    swprintf_s(clsidKey, L"SOFTWARE\\Classes\\CLSID\\%s", VCAM_CLSID_STR);
    LONG rc = RegDeleteTreeW(HKEY_LOCAL_MACHINE, clsidKey);
    if (rc != ERROR_SUCCESS && rc != ERROR_FILE_NOT_FOUND) {
        return HRESULT_FROM_WIN32(rc);
    }
    return S_OK;
}
