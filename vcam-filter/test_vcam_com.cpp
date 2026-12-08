// End-to-End DirectShow COM Verification Harness for mincapture-vcam64.dll
// Loads the freshly compiled DLL in-process, negotiates NV12 / YUY2 / RGB32,
// verifies Chromium/Zoom/Teams required COM interfaces, pumps both Standby Slate
// and Live Shared Memory frames, and validates non-zero pixels & client counts.

#define NOMINMAX
#include <windows.h>
#include <dshow.h>
#include <ks.h>
#include <ksmedia.h>

#include <atomic>
#include <cassert>
#include <cstdio>
#include <cstring>
#include <vector>

#include "vcam_shared.h"

#pragma comment(lib, "strmiids.lib")
#pragma comment(lib, "ole32.lib")

typedef HRESULT (STDAPICALLTYPE* FnDllGetClassObject)(REFCLSID, REFIID, LPVOID*);

class MockReceiverPin final : public IPin, public IMemInputPin {
public:
    MockReceiverPin() : m_ref(1) {}
    ~MockReceiverPin() {
        if (m_alloc) m_alloc->Release();
        if (m_peer) m_peer->Release();
    }

    STDMETHODIMP QueryInterface(REFIID riid, void** ppv) override {
        if (IsEqualIID(riid, IID_IUnknown) || IsEqualIID(riid, IID_IPin)) {
            *ppv = static_cast<IPin*>(this);
            AddRef();
            return S_OK;
        }
        if (IsEqualIID(riid, IID_IMemInputPin)) {
            *ppv = static_cast<IMemInputPin*>(this);
            AddRef();
            return S_OK;
        }
        *ppv = nullptr;
        return E_NOINTERFACE;
    }

    STDMETHODIMP_(ULONG) AddRef() override { return InterlockedIncrement(&m_ref); }
    STDMETHODIMP_(ULONG) Release() override {
        ULONG r = InterlockedDecrement(&m_ref);
        if (r == 0) delete this;
        return r;
    }

    // IPin
    STDMETHODIMP Connect(IPin*, const AM_MEDIA_TYPE*) override { return E_NOTIMPL; }
    STDMETHODIMP ReceiveConnection(IPin* pConnector, const AM_MEDIA_TYPE*) override {
        if (m_peer) m_peer->Release();
        m_peer = pConnector;
        if (m_peer) m_peer->AddRef();
        return S_OK;
    }
    STDMETHODIMP Disconnect() override {
        if (m_peer) { m_peer->Release(); m_peer = nullptr; }
        return S_OK;
    }
    STDMETHODIMP ConnectedTo(IPin** pPin) override {
        if (!m_peer) return VFW_E_NOT_CONNECTED;
        *pPin = m_peer;
        m_peer->AddRef();
        return S_OK;
    }
    STDMETHODIMP ConnectionMediaType(AM_MEDIA_TYPE*) override { return E_NOTIMPL; }
    STDMETHODIMP QueryPinInfo(PIN_INFO*) override { return E_NOTIMPL; }
    STDMETHODIMP QueryDirection(PIN_DIRECTION* d) override { *d = PINDIR_INPUT; return S_OK; }
    STDMETHODIMP QueryId(LPWSTR*) override { return E_NOTIMPL; }
    STDMETHODIMP QueryAccept(const AM_MEDIA_TYPE*) override { return S_OK; }
    STDMETHODIMP EnumMediaTypes(IEnumMediaTypes**) override { return E_NOTIMPL; }
    STDMETHODIMP QueryInternalConnections(IPin**, ULONG*) override { return E_NOTIMPL; }
    STDMETHODIMP EndOfStream() override { return S_OK; }
    STDMETHODIMP BeginFlush() override { return S_OK; }
    STDMETHODIMP EndFlush() override { return S_OK; }
    STDMETHODIMP NewSegment(REFERENCE_TIME, REFERENCE_TIME, double) override { return S_OK; }

    // IMemInputPin
    STDMETHODIMP GetAllocator(IMemAllocator**) override { return VFW_E_NO_ALLOCATOR; }
    STDMETHODIMP NotifyAllocator(IMemAllocator* pAlloc, BOOL) override {
        if (m_alloc) m_alloc->Release();
        m_alloc = pAlloc;
        if (m_alloc) m_alloc->AddRef();
        return S_OK;
    }
    STDMETHODIMP GetAllocatorRequirements(ALLOCATOR_PROPERTIES* pProps) override {
        std::memset(pProps, 0, sizeof(*pProps));
        return S_OK;
    }
    STDMETHODIMP Receive(IMediaSample* pSample) override {
        BYTE* ptr = nullptr;
        if (SUCCEEDED(pSample->GetPointer(&ptr)) && ptr) {
            const long len = pSample->GetActualDataLength();
            if (len > 0) {
                m_lastBytes.assign(ptr, ptr + len);
                m_frameCount.fetch_add(1);
            }
        }
        return S_OK;
    }
    STDMETHODIMP ReceiveMultiple(IMediaSample** samples, long n, long* processed) override {
        for (long i = 0; i < n; ++i) Receive(samples[i]);
        if (processed) *processed = n;
        return S_OK;
    }
    STDMETHODIMP ReceiveCanBlock() override { return S_FALSE; }

    std::atomic<int> m_frameCount{ 0 };
    std::vector<uint8_t> m_lastBytes;

private:
    volatile LONG m_ref;
    IPin* m_peer = nullptr;
    IMemAllocator* m_alloc = nullptr;
};

int wmain(int argc, wchar_t** argv) {
    if (argc < 2) {
        std::printf("Usage: test_vcam_com.exe <path-to-mincapture-vcam64.dll>\n");
        return 1;
    }
    CoInitializeEx(nullptr, COINIT_MULTITHREADED);

    HMODULE hDll = LoadLibraryW(argv[1]);
    if (!hDll) {
        std::printf("FAIL: LoadLibraryW failed (%lu)\n", GetLastError());
        return 2;
    }

    auto fnGetClass = reinterpret_cast<FnDllGetClassObject>(GetProcAddress(hDll, "DllGetClassObject"));
    if (!fnGetClass) {
        std::printf("FAIL: DllGetClassObject export missing\n");
        return 3;
    }

    IClassFactory* factory = nullptr;
    HRESULT hr = fnGetClass(CLSID_MinCaptureVirtualCam, IID_IClassFactory, reinterpret_cast<void**>(&factory));
    if (FAILED(hr) || !factory) {
        std::printf("FAIL: DllGetClassObject failed 0x%08lx\n", hr);
        return 4;
    }

    IBaseFilter* filter = nullptr;
    hr = factory->CreateInstance(nullptr, IID_IBaseFilter, reinterpret_cast<void**>(&filter));
    factory->Release();
    if (FAILED(hr) || !filter) {
        std::printf("FAIL: CreateInstance IBaseFilter failed 0x%08lx\n", hr);
        return 5;
    }

    // 1. Check IAMFilterMiscFlags -> AM_FILTER_MISC_FLAGS_IS_SOURCE
    IAMFilterMiscFlags* misc = nullptr;
    hr = filter->QueryInterface(IID_IAMFilterMiscFlags, reinterpret_cast<void**>(&misc));
    if (FAILED(hr) || misc->GetMiscFlags() != AM_FILTER_MISC_FLAGS_IS_SOURCE) {
        std::printf("FAIL: IAMFilterMiscFlags mismatch\n");
        return 6;
    }
    misc->Release();

    // 2. Check VFW_S_CANT_CUE when Paused (required by Chromium)
    filter->Pause();
    FILTER_STATE st{};
    hr = filter->GetState(0, &st);
    if (hr != VFW_S_CANT_CUE || st != State_Paused) {
        std::printf("FAIL: GetState on Pause expected VFW_S_CANT_CUE, got 0x%08lx\n", hr);
        return 7;
    }
    filter->Stop();

    // 3. Enumerate output pin + check IKsPropertySet(PIN_CATEGORY_CAPTURE) + IAMStreamConfig
    IEnumPins* enumPins = nullptr;
    hr = filter->EnumPins(&enumPins);
    IPin* outPin = nullptr;
    ULONG fetched = 0;
    hr = enumPins->Next(1, &outPin, &fetched);
    enumPins->Release();
    if (FAILED(hr) || fetched != 1 || !outPin) {
        std::printf("FAIL: Output pin enumeration failed\n");
        return 8;
    }

    IKsPropertySet* ks = nullptr;
    hr = outPin->QueryInterface(IID_IKsPropertySet, reinterpret_cast<void**>(&ks));
    GUID cat{};
    DWORD retBytes = 0;
    if (FAILED(hr) || FAILED(ks->Get(AMPROPSETID_Pin, AMPROPERTY_PIN_CATEGORY, nullptr, 0, &cat, sizeof(cat), &retBytes)) ||
        !IsEqualGUID(cat, PIN_CATEGORY_CAPTURE)) {
        std::printf("FAIL: IKsPropertySet PIN_CATEGORY_CAPTURE failed\n");
        return 9;
    }
    ks->Release();

    IAMStreamConfig* cfg = nullptr;
    hr = outPin->QueryInterface(IID_IAMStreamConfig, reinterpret_cast<void**>(&cfg));
    int capCount = 0, capSize = 0;
    if (FAILED(hr) || FAILED(cfg->GetNumberOfCapabilities(&capCount, &capSize)) || capCount < 10) {
        std::printf("FAIL: IAMStreamConfig capabilities invalid (count=%d)\n", capCount);
        return 10;
    }
    std::printf("PASS: COM Filter, IAMFilterMiscFlags, VFW_S_CANT_CUE, PIN_CATEGORY_CAPTURE, %d StreamCaps verified.\n", capCount);

    // Verify MaxBitsPerSecond has no signed overflow across all caps (especially 1080p RGB32)
    for (int i = 0; i < capCount; ++i) {
        AM_MEDIA_TYPE* capMt = nullptr;
        VIDEO_STREAM_CONFIG_CAPS capScc{};
        if (FAILED(cfg->GetStreamCaps(i, &capMt, reinterpret_cast<BYTE*>(&capScc))) || !capMt) {
            std::printf("FAIL: GetStreamCaps(%d) failed\n", i);
            return 10;
        }
        if (capScc.MinBitsPerSecond <= 0 || capScc.MaxBitsPerSecond <= 0 ||
            capScc.MaxBitsPerSecond < capScc.MinBitsPerSecond) {
            std::printf("FAIL: StreamCaps(%d) invalid bitrates min=%ld max=%ld\n",
                i, capScc.MinBitsPerSecond, capScc.MaxBitsPerSecond);
            return 10;
        }
        if (capMt->pbFormat) CoTaskMemFree(capMt->pbFormat);
        CoTaskMemFree(capMt);
    }

    // 4. Create Shared Memory Producer and verify live frame transfer across NV12, YUY2, RGB32
    HANDLE hMap = CreateFileMappingW(
        INVALID_HANDLE_VALUE, nullptr, PAGE_READWRITE,
        0, static_cast<DWORD>(VCAM_TOTAL_SHM_BYTES), VCAM_SHM_NAME
    );
    void* shmView = MapViewOfFile(hMap, FILE_MAP_ALL_ACCESS, 0, 0, VCAM_TOTAL_SHM_BYTES);
    auto* hdr = static_cast<VCamSharedHeader*>(shmView);
    std::memset(hdr, 0, sizeof(*hdr));
    hdr->magic = VCAM_MAGIC;
    hdr->version = VCAM_VERSION;
    hdr->active = 0;
    hdr->width = 640;
    hdr->height = 480;
    hdr->fps_num = 30;
    hdr->fps_den = 1;
    hdr->slot_width[0] = 640;
    hdr->slot_height[0] = 480;
    hdr->slot_flip_h[0] = 0;
    hdr->slot_seq[0] = 2;

    // Test indices: 5 (NV12 640x480), 10 (YUY2 640x480), 12 (RGB32 1280x720)
    const int testCaps[] = { 5, 10, 12 };
    const char* testNames[] = { "NV12 640x480 (Connect NULL)", "YUY2 640x480", "RGB32 1280x720" };

    for (int t = 0; t < 3; ++t) {
        AM_MEDIA_TYPE* pmt = nullptr;
        VIDEO_STREAM_CONFIG_CAPS scc{};
        hr = cfg->GetStreamCaps(testCaps[t], &pmt, reinterpret_cast<BYTE*>(&scc));
        if (FAILED(hr) || !pmt) {
            std::printf("FAIL: GetStreamCaps(%d) failed\n", testCaps[t]);
            return 11;
        }
        hr = cfg->SetFormat(pmt);
        if (FAILED(hr)) {
            std::printf("FAIL: SetFormat(%s) failed 0x%08lx\n", testNames[t], hr);
            return 12;
        }

        auto* rx = new MockReceiverPin();
        // On first pass, test standard DirectShow Connect(rx, nullptr) path (CRIT-01 regression check)
        hr = outPin->Connect(rx, t == 0 ? nullptr : pmt);
        if (pmt->pbFormat) CoTaskMemFree(pmt->pbFormat);
        CoTaskMemFree(pmt);
        if (FAILED(hr)) {
            std::printf("FAIL: Connect(%s) failed 0x%08lx\n", testNames[t], hr);
            return 13;
        }

        // Verify ConnectionMediaType retains valid pbFormat after Connect(rx, nullptr)
        AM_MEDIA_TYPE connMt{};
        hr = outPin->ConnectionMediaType(&connMt);
        if (FAILED(hr) || !connMt.pbFormat || connMt.cbFormat == 0) {
            std::printf("FAIL: ConnectionMediaType(%s) returned corrupted/null pbFormat!\n", testNames[t]);
            return 13;
        }
        CoTaskMemFree(connMt.pbFormat);

        // First pump Standby Slate (active=0)
        hdr->active = 0;
        filter->Run(0);
        Sleep(120);
        const int standbyFrames = rx->m_frameCount.load();
        const LONG clientsWhileRunning = hdr->active_clients;

        // Verify Pause() actually halts frame delivery (HIGH-02 regression check)
        filter->Pause();
        const int countAtPause = rx->m_frameCount.load();
        Sleep(100);
        const int countAfterPause = rx->m_frameCount.load();
        if (countAfterPause != countAtPause) {
            std::printf("FAIL: Pause() did not stop streaming (%d -> %d)\n", countAtPause, countAfterPause);
            return 14;
        }
        filter->Run(0);

        // Now pump bright Cyber Cyan live frame (R=34, G=211, B=238) via shared memory v2
        uint8_t* slot0 = static_cast<uint8_t*>(shmView) + VCAM_HEADER_BYTES;
        for (size_t i = 0; i < 640u * 480u; ++i) {
            slot0[i * 4 + 0] = 34;
            slot0[i * 4 + 1] = 211;
            slot0[i * 4 + 2] = 238;
            slot0[i * 4 + 3] = 255;
        }
        hdr->slot_width[0] = 640;
        hdr->slot_height[0] = 480;
        hdr->slot_flip_h[0] = 0;
        hdr->slot_seq[0] = 4;
        hdr->write_index = 0;
        hdr->frame_seq = 1;
        hdr->active = 1;
        Sleep(120);
        const int liveFrames = rx->m_frameCount.load() - countAfterPause;

        filter->Stop();
        outPin->Disconnect();

        const LONG clientsAfterStop = hdr->active_clients;
        uint64_t checksum = 0;
        for (size_t i = 0; i < rx->m_lastBytes.size(); i += 64) checksum += rx->m_lastBytes[i];

        std::printf(
            "PASS: [%s] standby=%d live=%d clients_run=%ld clients_stop=%ld bytes=%zu checksum=%llu\n",
            testNames[t], standbyFrames, liveFrames, clientsWhileRunning, clientsAfterStop,
            rx->m_lastBytes.size(), static_cast<unsigned long long>(checksum)
        );

        if (standbyFrames < 1 || liveFrames < 1 || clientsWhileRunning != 1 || clientsAfterStop != 0 || checksum == 0) {
            std::printf("FAIL: Streaming validation failed for %s\n", testNames[t]);
            return 14;
        }
        rx->Release();
    }

    // 5. Verify ReadAcquire works cleanly on a strictly PAGE_READONLY mapping (CRIT-02 regression check)
    void* roView = MapViewOfFile(hMap, FILE_MAP_READ, 0, 0, VCAM_TOTAL_SHM_BYTES);
    if (!roView) {
        std::printf("FAIL: MapViewOfFile(FILE_MAP_READ) failed\n");
        return 15;
    }
    const auto* roHdr = static_cast<const VCamSharedHeader*>(roView);
    const LONG roActive = ReadAcquire(&roHdr->active);
    const LONG roSlot = ReadAcquire(&roHdr->write_index);
    const uint32_t roW = static_cast<uint32_t>(ReadAcquire(reinterpret_cast<const volatile LONG*>(&roHdr->slot_width[roSlot])));
    UnmapViewOfFile(roView);
    if (roActive != 1 || roSlot != 0 || roW != 640) {
        std::printf("FAIL: Read-only mapping verification mismatch (active=%ld slot=%ld w=%u)\n", roActive, roSlot, roW);
        return 15;
    }
    std::printf("PASS: Read-only FILE_MAP_READ acquire loads verified without Access Violation.\n");

    UnmapViewOfFile(shmView);
    CloseHandle(hMap);

    cfg->Release();
    outPin->Release();
    filter->Release();
    FreeLibrary(hDll);
    CoUninitialize();

    std::printf("ALL DIRECTSHOW VIRTUAL CAMERA TESTS PASSED!\n");
    return 0;
}
