using System.Runtime.InteropServices;
using System.Text;
using System.Text.Json;
using MinCapture.App.Models;

namespace MinCapture.App.Services;

/// <summary>
/// Thread-safe P/Invoke bridge into `mincapture_ffi.dll` (Rust `mincapture-core`).
/// Provides async JSON-RPC command dispatch, real-time native event streaming, and
/// zero-JPEG direct RGBA8 frame memory copies for 60 FPS Broadcast Studio &amp; Overlay.
/// </summary>
public sealed class NativeCoreBridge : IDisposable
{
    private const string DllName = "mincapture_ffi";

    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    private delegate void NativeEventCallback(nint eventNamePtr, nint payloadJsonPtr);

    [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
    private static extern nint mincapture_init(NativeEventCallback? cb);

    [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
    private static extern void mincapture_shutdown(nint handle);

    [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
    private static extern void mincapture_free_string(nint ptr);

    [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
    private static extern nint mincapture_invoke(nint handle, byte[] methodUtf8, byte[] paramsJsonUtf8);

    [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
    private static extern int mincapture_broadcast_copy_frame(
        nint handle,
        byte isPreview,
        ulong lastSeq,
        nint outBuf,
        nuint outCap,
        out ulong outSeq,
        out uint outWidth,
        out uint outHeight);

    [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
    private static extern int mincapture_webcam_copy_frame(
        nint handle,
        ulong lastSeq,
        nint outBuf,
        nuint outCap,
        out ulong outSeq,
        out uint outWidth,
        out uint outHeight);

    [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
    private static extern int mincapture_session_copy_rgba(
        nint handle,
        byte[] sessionIdUtf8,
        nint outBuf,
        nuint outCap,
        out uint outWidth,
        out uint outHeight);

    [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
    private static extern nint mincapture_save_annotated_rgba(
        nint handle,
        nint rgbaPtr,
        nuint rgbaLen,
        uint width,
        uint height,
        byte[] optionsJsonUtf8);

    public static readonly JsonSerializerOptions JsonOpts = new()
    {
        PropertyNamingPolicy = JsonNamingPolicy.CamelCase,
        PropertyNameCaseInsensitive = true,
        DefaultIgnoreCondition = System.Text.Json.Serialization.JsonIgnoreCondition.WhenWritingNull
    };

    // ReaderWriterLockSlim guarantees Dispose() / mincapture_shutdown() waits until every
    // in-flight P/Invoke call finishes before freeing the native Rust MinCaptureHandle.
    private readonly ReaderWriterLockSlim _handleLock = new(LockRecursionPolicy.NoRecursion);
    private nint _handle;
    private readonly NativeEventCallback _callbackKeepAlive;
    private volatile bool _disposed;

    public event Action<string, string>? CoreEventReceived;

    public NativeCoreBridge()
    {
        _callbackKeepAlive = OnNativeEvent;
        _handle = mincapture_init(_callbackKeepAlive);
        if (_handle == nint.Zero)
        {
            throw new InvalidOperationException("Failed to initialize mincapture_ffi.dll core engine.");
        }
    }

    private void OnNativeEvent(nint eventNamePtr, nint payloadJsonPtr)
    {
        if (_disposed) return;
        try
        {
            var ev = Marshal.PtrToStringUTF8(eventNamePtr) ?? "";
            var json = Marshal.PtrToStringUTF8(payloadJsonPtr) ?? "{}";
            CoreEventReceived?.Invoke(ev, json);
        }
        catch
        {
            // Never allow managed exceptions to unwind across Rust FFI boundary
        }
    }

    private static byte[] ToNullTerminatedUtf8(string s)
    {
        var count = Encoding.UTF8.GetByteCount(s);
        var buf = new byte[count + 1];
        Encoding.UTF8.GetBytes(s, 0, s.Length, buf, 0);
        buf[count] = 0;
        return buf;
    }

    public T InvokeSync<T>(string method, object? parameters = null)
    {
        _handleLock.EnterReadLock();
        try
        {
            if (_disposed || _handle == nint.Zero)
                throw new ObjectDisposedException(nameof(NativeCoreBridge));

            var jsonParams = parameters is null ? "{}" : JsonSerializer.Serialize(parameters, JsonOpts);
            var resPtr = mincapture_invoke(_handle, ToNullTerminatedUtf8(method), ToNullTerminatedUtf8(jsonParams));
            if (resPtr == nint.Zero)
                throw new InvalidOperationException($"Null response from Rust FFI method '{method}'");

            try
            {
                var raw = Marshal.PtrToStringUTF8(resPtr)
                          ?? throw new InvalidOperationException("Invalid UTF-8 from Rust FFI");
                var env = JsonSerializer.Deserialize<FfiEnvelope<T>>(raw, JsonOpts)
                          ?? throw new InvalidOperationException($"Failed parsing response envelope for '{method}'");
                if (!env.Ok)
                {
                    throw new InvalidOperationException(env.Error ?? $"Rust FFI error in '{method}'");
                }
                return env.Data!;
            }
            finally
            {
                mincapture_free_string(resPtr);
            }
        }
        finally
        {
            _handleLock.ExitReadLock();
        }
    }

    public Task<T> InvokeAsync<T>(string method, object? parameters = null) =>
        Task.Run(() => InvokeSync<T>(method, parameters));

    public Task InvokeVoidAsync(string method, object? parameters = null) =>
        Task.Run(() => InvokeSync<JsonElement>(method, parameters));

    /// <summary>
    /// Zero-JPEG direct copy of latest Broadcast DX12 RGBA8 frame into an Avalonia WriteableBitmap buffer.
    /// Returns: 1 = copied, 0 = unchanged, -1 = buffer too small (outWidth/outHeight populated), -2 = no frame yet.
    /// </summary>
    public int CopyBroadcastFrame(
        bool isPreview,
        ulong lastSeq,
        nint destBuffer,
        nuint destCapacity,
        out ulong seq,
        out uint width,
        out uint height)
    {
        if (_disposed)
        {
            seq = 0; width = 0; height = 0;
            return -2;
        }
        if (!_handleLock.TryEnterReadLock(0))
        {
            seq = 0; width = 0; height = 0;
            return -2;
        }
        try
        {
            if (_disposed || _handle == nint.Zero)
            {
                seq = 0;
                width = 0;
                height = 0;
                return -2;
            }
            return mincapture_broadcast_copy_frame(
                _handle,
                isPreview ? (byte)1 : (byte)0,
                lastSeq,
                destBuffer,
                destCapacity,
                out seq,
                out width,
                out height);
        }
        finally
        {
            _handleLock.ExitReadLock();
        }
    }

    public int CopyWebcamFrame(
        ulong lastSeq,
        nint destBuffer,
        nuint destCapacity,
        out ulong seq,
        out uint width,
        out uint height)
    {
        if (_disposed || !_handleLock.TryEnterReadLock(0))
        {
            seq = 0; width = 0; height = 0;
            return -2;
        }
        try
        {
            if (_disposed || _handle == nint.Zero)
            {
                seq = 0; width = 0; height = 0;
                return -2;
            }
            return mincapture_webcam_copy_frame(
                _handle,
                lastSeq,
                destBuffer,
                destCapacity,
                out seq,
                out width,
                out height);
        }
        finally
        {
            _handleLock.ExitReadLock();
        }
    }

    public int CopySessionRgba(string sessionId, nint destBuffer, nuint destCapacity, out uint width, out uint height)
    {
        _handleLock.EnterReadLock();
        try
        {
            if (_disposed || _handle == nint.Zero)
            {
                width = 0;
                height = 0;
                return -2;
            }
            return mincapture_session_copy_rgba(
                _handle,
                ToNullTerminatedUtf8(sessionId),
                destBuffer,
                destCapacity,
                out width,
                out height);
        }
        finally
        {
            _handleLock.ExitReadLock();
        }
    }

    public Task<CaptureRecord?> SaveAnnotatedRgbaAsync(
        byte[] rgbaBytes,
        uint width,
        uint height,
        string? captureId,
        string? title,
        bool copyToClipboard,
        bool saveAsNew,
        bool clipboardOnly)
    {
        var requiredBytes = (long)width * height * 4;
        if (width == 0 || height == 0 || rgbaBytes.Length < requiredBytes)
            throw new ArgumentException("RGBA buffer length is smaller than width * height * 4.", nameof(rgbaBytes));

        return Task.Run(() =>
        {
            _handleLock.EnterReadLock();
            try
            {
                if (_disposed || _handle == nint.Zero)
                    throw new ObjectDisposedException(nameof(NativeCoreBridge));

                var opts = JsonSerializer.Serialize(new
                {
                    captureId,
                    title,
                    copyToClipboard,
                    saveAsNew,
                    clipboardOnly
                }, JsonOpts);

                var handle = GCHandle.Alloc(rgbaBytes, GCHandleType.Pinned);
                try
                {
                    var resPtr = mincapture_save_annotated_rgba(
                        _handle,
                        handle.AddrOfPinnedObject(),
                        (nuint)rgbaBytes.Length,
                        width,
                        height,
                        ToNullTerminatedUtf8(opts));
                    if (resPtr == nint.Zero)
                        throw new InvalidOperationException("Null response from save_annotated_rgba");
                    try
                    {
                        var raw = Marshal.PtrToStringUTF8(resPtr) ?? "{}";
                        var env = JsonSerializer.Deserialize<FfiEnvelope<CaptureRecord?>>(raw, JsonOpts);
                        if (env is null || !env.Ok)
                            throw new InvalidOperationException(env?.Error ?? "Failed saving annotated image");
                        return env.Data;
                    }
                    finally
                    {
                        mincapture_free_string(resPtr);
                    }
                }
                finally
                {
                    handle.Free();
                }
            }
            finally
            {
                _handleLock.ExitReadLock();
            }
        });
    }

    public void Dispose()
    {
        if (_disposed) return;
        _disposed = true;
        _handleLock.EnterWriteLock();
        try
        {
            var h = Interlocked.Exchange(ref _handle, nint.Zero);
            if (h != nint.Zero)
            {
                mincapture_shutdown(h);
            }
        }
        finally
        {
            _handleLock.ExitWriteLock();
            GC.KeepAlive(_callbackKeepAlive);
            _handleLock.Dispose();
        }
    }
}
