pub mod engine;
pub mod models;
pub mod postprocess;
pub mod preprocess;
pub mod winrt_fallback;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrTextBlock {
    pub text: String,
    pub confidence: f32,
    pub polygon: [[f32; 2]; 4],
    pub bbox: [f32; 4], // [x, y, width, height]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrResult {
    pub full_text: String,
    pub blocks: Vec<OcrTextBlock>,
    pub elapsed_ms: u64,
    pub engine: String,
    pub language: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrModelStatus {
    pub models_dir: String,
    pub det_ready: bool,
    pub rec_ready: bool,
    pub dict_ready: bool,
    pub onnx_ready: bool,
    pub winrt_available: bool,
    pub winrt_languages: Vec<String>,
    pub total_size_bytes: u64,
}
