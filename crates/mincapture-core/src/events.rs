use std::sync::Arc;

/// UI-framework-agnostic event publisher used by `mincapture-core` to deliver
/// real-time telemetry (broadcast stats, VU meters, scroll/export progress,
/// input HUD events, recorder state) to either the Native Avalonia shell or
/// the legacy Tauri WebView shell.
pub trait CoreEventSink: Send + Sync + 'static {
    fn emit_json(&self, event: &str, payload_json: String);
}

pub type EventSink = Arc<dyn CoreEventSink>;

/// Default no-op sink useful in unit tests and headless execution.
pub struct NoopEventSink;

impl CoreEventSink for NoopEventSink {
    fn emit_json(&self, _event: &str, _payload_json: String) {}
}

pub fn noop_event_sink() -> EventSink {
    Arc::new(NoopEventSink)
}

/// Serializes `payload` to JSON and publishes it through `sink`.
pub fn emit_event<T: serde::Serialize>(sink: &EventSink, event: &str, payload: &T) {
    if let Ok(json) = serde_json::to_string(payload) {
        sink.emit_json(event, json);
    }
}
