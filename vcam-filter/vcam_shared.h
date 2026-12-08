#pragma once

#include <windows.h>
#include <cstdint>

// {B8E4C712-9F3A-4D2E-A61B-5C8D9E2F4A10}
static const GUID CLSID_MinCaptureVirtualCam = {
    0xb8e4c712, 0x9f3a, 0x4d2e, { 0xa6, 0x1b, 0x5c, 0x8d, 0x9e, 0x2f, 0x4a, 0x10 }
};

static constexpr wchar_t VCAM_CLSID_STR[] = L"{B8E4C712-9F3A-4D2E-A61B-5C8D9E2F4A10}";
static constexpr wchar_t VCAM_FRIENDLY_NAME[] = L"MinCapture Virtual Camera";
static constexpr wchar_t VCAM_SHM_NAME[] = L"Local\\MinCaptureVirtualCam_v1";

static constexpr uint32_t VCAM_MAGIC = 0x4D435643u; // 'MCVC'
static constexpr uint32_t VCAM_VERSION = 2u;
static constexpr uint32_t VCAM_MAX_WIDTH = 1920u;
static constexpr uint32_t VCAM_MAX_HEIGHT = 1080u;
static constexpr uint32_t VCAM_SLOT_BYTES = VCAM_MAX_WIDTH * VCAM_MAX_HEIGHT * 4u; // 8,294,400 bytes
static constexpr uint32_t VCAM_SLOTS = 3u;

#pragma pack(push, 8)
struct VCamSharedHeader {
    uint32_t magic;
    uint32_t version;
    volatile LONG active;           // 1 = live producer streaming, 0 = standby slate
    volatile LONG write_index;      // 0..2 latest committed RGBA32 slot
    volatile ULONG64 frame_seq;     // monotonic frame counter
    volatile ULONG64 timestamp_100ns;
    volatile uint32_t width;        // latest source width (<= 1920)
    volatile uint32_t height;       // latest source height (<= 1080)
    volatile uint32_t fps_num;      // e.g. 30 or 60
    volatile uint32_t fps_den;      // 1
    volatile uint32_t flip_h;       // 0 or 1 horizontal mirror
    volatile LONG active_clients;   // atomic connected client count
    volatile uint32_t slot_width[VCAM_SLOTS];   // per-slot frame width (prevents dimension tearing)
    volatile uint32_t slot_height[VCAM_SLOTS];  // per-slot frame height
    volatile uint32_t slot_flip_h[VCAM_SLOTS];  // per-slot horizontal mirror flag
    volatile uint32_t slot_seq[VCAM_SLOTS];     // per-slot seqlock counter (even = stable, odd = writing)
    uint8_t reserved[16];
};
#pragma pack(pop)

static_assert(sizeof(VCamSharedHeader) == 120, "VCamSharedHeader ABI size must stay 120 bytes");

static constexpr size_t VCAM_HEADER_BYTES = sizeof(VCamSharedHeader);
static constexpr size_t VCAM_TOTAL_SHM_BYTES =
    VCAM_HEADER_BYTES + static_cast<size_t>(VCAM_SLOTS) * static_cast<size_t>(VCAM_SLOT_BYTES);
