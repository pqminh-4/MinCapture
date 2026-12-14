use std::path::Path;
use std::sync::OnceLock;
use std::time::Instant;

use image::RgbaImage;
use ort::environment::Environment;
use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;
use ort::value::Tensor;

use crate::capture::screen::crop_rgba_buffer;
use crate::ocr::models::{
    det_model_path, dict_file_path, load_dictionary, rec_model_path, verify_installed_manifest,
};
use crate::ocr::postprocess::{decode_ctc_logits, extract_dbnet_boxes, reconstruct_layout};
use crate::ocr::preprocess::{prepare_detection_input, prepare_recognition_crop};
use crate::ocr::winrt_fallback;
use crate::ocr::{OcrResult, OcrTextBlock};

/// Process-wide singleton ORT environment. `ort 2.0` permits only ONE `Environment::build()`
/// per process lifetime, so reusing this `OnceLock` keeps `invalidate()` / model reload working.
static ORT_ENV: OnceLock<Result<Environment, String>> = OnceLock::new();

pub(crate) fn shared_ort_env() -> Result<&'static Environment, String> {
    ORT_ENV
        .get_or_init(|| {
            ort::init()
                .with_name("MinCapture")
                .build()
                .map_err(|e| format!("ort environment init error: {e}"))
        })
        .as_ref()
        .map_err(Clone::clone)
}

pub struct OnnxOcrSessions {
    det_session: Session,
    rec_session: Session,
    dictionary: Vec<String>,
}

impl OnnxOcrSessions {
    pub fn load(models_dir: &Path) -> Result<Self, String> {
        let det_path = det_model_path(models_dir);
        let rec_path = rec_model_path(models_dir);
        let dict_path = dict_file_path(models_dir);

        if !det_path.exists() || !rec_path.exists() || !dict_path.exists() {
            return Err("ONNX OCR models not installed yet".to_string());
        }
        verify_installed_manifest(models_dir)?;

        let dictionary = load_dictionary(&dict_path)?;

        let threads = std::thread::available_parallelism()
            .map(|n| n.get().clamp(2, 6))
            .unwrap_or(4);

        let env = shared_ort_env()?;

        let det_session = Session::builder(env)
            .map_err(|e| format!("ort det builder error: {e}"))?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|e| e.to_string())?
            .with_intra_threads(threads)
            .map_err(|e| e.to_string())?
            .commit_from_file(&det_path)
            .map_err(|e| format!("Failed loading det.onnx: {e}"))?;

        let rec_session = Session::builder(env)
            .map_err(|e| format!("ort rec builder error: {e}"))?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|e| e.to_string())?
            .with_intra_threads(threads)
            .map_err(|e| e.to_string())?
            .commit_from_file(&rec_path)
            .map_err(|e| format!("Failed loading rec.onnx: {e}"))?;

        Ok(Self {
            det_session,
            rec_session,
            dictionary,
        })
    }

    fn recognize_single_tile(&mut self, img: &RgbaImage, y_offset: f32) -> Result<Vec<OcrTextBlock>, String> {
        let prep = prepare_detection_input(img);

        let det_input = Tensor::from_array((
            [1usize, 3, prep.tensor_h, prep.tensor_w],
            prep.tensor_data.into_boxed_slice(),
        ))
        .map_err(|e| format!("Det tensor error: {e}"))?;

        let det_outputs = self
            .det_session
            .run(ort::inputs![det_input])
            .map_err(|e| format!("Det inference failed: {e}"))?;

        let (det_shape, det_slice) = det_outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("Det output extract failed: {e}"))?;

        let out_h_i64 = det_shape.get(2).copied().unwrap_or(prep.tensor_h as i64);
        let out_w_i64 = det_shape.get(3).copied().unwrap_or(prep.tensor_w as i64);
        if out_h_i64 <= 0 || out_w_i64 <= 0 {
            return Err("Invalid DBNet detection output dimensions".to_string());
        }
        let out_h = out_h_i64 as usize;
        let out_w = out_w_i64 as usize;

        let boxes = extract_dbnet_boxes(
            det_slice,
            out_w,
            out_h,
            prep.working_image.width() as f32 / out_w.max(1) as f32,
            prep.working_image.height() as f32 / out_h.max(1) as f32,
            prep.working_image.width(),
            prep.working_image.height(),
        );

        let work_raw = prep.working_image.as_raw();
        let work_w = prep.working_image.width();
        let work_h = prep.working_image.height();

        let mut blocks: Vec<OcrTextBlock> = Vec::with_capacity(boxes.len());

        for b in boxes {
            let bw = b.x2.saturating_sub(b.x1);
            let bh = b.y2.saturating_sub(b.y1);
            let Ok(crop) = crop_rgba_buffer(work_raw, work_w, work_h, b.x1 as i32, b.y1 as i32, bw, bh)
            else {
                continue;
            };

            let (rec_data, rec_h, rec_w) = prepare_recognition_crop(&crop);
            let Ok(rec_input) =
                Tensor::from_array(([1usize, 3, rec_h, rec_w], rec_data.into_boxed_slice()))
            else {
                continue;
            };

            let rec_outputs = match self.rec_session.run(ort::inputs![rec_input]) {
                Ok(o) => o,
                Err(err) => {
                    tracing::warn!("ONNX recognizer inference error: {err}");
                    continue;
                }
            };
            let Ok((rec_shape, rec_slice)) = rec_outputs[0].try_extract_tensor::<f32>() else {
                continue;
            };

            let ts_i64 = rec_shape.get(1).copied().unwrap_or(0);
            let nc_i64 = rec_shape.get(2).copied().unwrap_or(0);
            if ts_i64 <= 0 || nc_i64 <= 0 {
                continue;
            }
            let (text, conf) = decode_ctc_logits(
                rec_slice,
                ts_i64 as usize,
                nc_i64 as usize,
                &self.dictionary,
            );

            if text.is_empty() || conf < 0.35 {
                continue;
            }

            let max_w = img.width().max(1) as f32;
            let max_h = img.height().max(1) as f32;
            let ox1 = ((b.x1 as f32 - prep.pad_px as f32) / prep.upscale_factor)
                .clamp(0.0, (max_w - 1.0).max(0.0));
            let oy1_local = ((b.y1 as f32 - prep.pad_px as f32) / prep.upscale_factor)
                .clamp(0.0, (max_h - 1.0).max(0.0));
            let ox2 = ((b.x2 as f32 - prep.pad_px as f32) / prep.upscale_factor)
                .clamp(ox1 + 1.0, max_w);
            let oy2_local = ((b.y2 as f32 - prep.pad_px as f32) / prep.upscale_factor)
                .clamp(oy1_local + 1.0, max_h);
            let oy1 = oy1_local + y_offset;
            let oy2 = oy2_local + y_offset;
            let obw = (ox2 - ox1).max(1.0);
            let obh = (oy2 - oy1).max(1.0);

            blocks.push(OcrTextBlock {
                text,
                confidence: conf,
                polygon: [[ox1, oy1], [ox2, oy1], [ox2, oy2], [ox1, oy2]],
                bbox: [ox1, oy1, obw, obh],
            });
        }

        Ok(blocks)
    }

    pub fn recognize(
        &mut self,
        img: &RgbaImage,
        preserve_code_indent: bool,
        language: &str,
    ) -> Result<OcrResult, String> {
        let started = Instant::now();
        let (w, h) = img.dimensions();
        if w == 0 || h == 0 {
            return Err("Empty image for OCR".to_string());
        }

        // For tall screenshots (including 1920x3500 scrolling pages), slice into overlapping
        // vertical tiles so DBNet never shrinks text down to unreadable smudges!
        let mut blocks = if h > 1600 && (h as f32) > (w as f32 * 1.35) {
            let tile_h = 1200u32;
            let overlap = 120u32;
            let step = tile_h - overlap;
            let mut merged: Vec<OcrTextBlock> = Vec::new();
            let mut any_tile_ok = false;
            let mut last_err = String::new();
            let mut y = 0u32;
            while y < h {
                let cur_h = tile_h.min(h - y);
                match crop_rgba_buffer(img.as_raw(), w, h, 0, y as i32, w, cur_h)
                    .and_then(|tile| self.recognize_single_tile(&tile, y as f32))
                {
                    Ok(tile_blocks) => {
                        any_tile_ok = true;
                        for blk in tile_blocks {
                            // Deduplicate blocks recognized twice inside the 120px overlap strip;
                            // prefer the intact higher-confidence / longer recognition when replacing.
                            if let Some(existing) = merged.iter_mut().find(|m| {
                                let dx = (m.bbox[0] - blk.bbox[0]).abs();
                                let dy = (m.bbox[1] - blk.bbox[1]).abs();
                                let line_tol = (m.bbox[3].min(blk.bbox[3]) * 0.55).clamp(6.0, 14.0);
                                dx < 20.0 && dy < line_tol
                            }) {
                                if blk.confidence > existing.confidence + 0.05
                                    || (blk.text.len() > existing.text.len()
                                        && blk.confidence >= existing.confidence - 0.05)
                                {
                                    *existing = blk;
                                }
                            } else {
                                merged.push(blk);
                            }
                        }
                    }
                    Err(e) => {
                        last_err = e;
                    }
                }
                if y + cur_h >= h {
                    break;
                }
                y += step;
            }
            if !any_tile_ok && !last_err.is_empty() {
                return Err(last_err);
            }
            merged
        } else {
            self.recognize_single_tile(img, 0.0)?
        };

        let full_text = reconstruct_layout(&mut blocks, preserve_code_indent);
        let lang_label = if language.trim().is_empty() {
            "vi-en"
        } else {
            language
        };

        Ok(OcrResult {
            full_text,
            blocks,
            elapsed_ms: started.elapsed().as_millis() as u64,
            engine: "ppocr-v5-onnx".to_string(),
            language: lang_label.to_string(),
        })
    }
}

#[derive(Default)]
pub struct LocalOcrManager {
    sessions: Option<OnnxOcrSessions>,
    last_load_failed: bool,
}

impl LocalOcrManager {
    pub fn invalidate(&mut self) {
        self.sessions = None;
        self.last_load_failed = false;
    }

    pub fn recognize(
        &mut self,
        models_dir: &Path,
        img: &RgbaImage,
        prefer_engine: &str,
        preserve_code_indent: bool,
    ) -> Result<OcrResult, String> {
        self.recognize_with_language(models_dir, img, prefer_engine, "vi-en", preserve_code_indent)
    }

    pub fn recognize_with_language(
        &mut self,
        models_dir: &Path,
        img: &RgbaImage,
        prefer_engine: &str,
        language: &str,
        preserve_code_indent: bool,
    ) -> Result<OcrResult, String> {
        if prefer_engine != "winrt" {
            if self.sessions.is_none() && !self.last_load_failed {
                match OnnxOcrSessions::load(models_dir) {
                    Ok(loaded) => self.sessions = Some(loaded),
                    Err(err) => {
                        self.last_load_failed = true;
                        tracing::warn!("ONNX OCR unavailable ({err}); falling back to WinRT OCR");
                    }
                }
            }
            if let Some(ref mut sess) = self.sessions {
                match sess.recognize(img, preserve_code_indent, language) {
                    Ok(res) => return Ok(res),
                    Err(err) => {
                        tracing::warn!("ONNX OCR inference failed ({err}); falling back to WinRT OCR");
                    }
                }
            }
        }

        winrt_fallback::recognize_with_winrt_lang(img, preserve_code_indent, language)
    }
}
