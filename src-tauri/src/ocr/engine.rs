use std::path::Path;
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

pub struct OnnxOcrSessions {
    _env: Environment,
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

        let env = ort::init()
            .with_name("MinCapture")
            .build()
            .map_err(|e| format!("ort environment init error: {e}"))?;

        let det_session = Session::builder(&env)
            .map_err(|e| format!("ort det builder error: {e}"))?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|e| e.to_string())?
            .with_intra_threads(threads)
            .map_err(|e| e.to_string())?
            .commit_from_file(&det_path)
            .map_err(|e| format!("Failed loading det.onnx: {e}"))?;

        let rec_session = Session::builder(&env)
            .map_err(|e| format!("ort rec builder error: {e}"))?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|e| e.to_string())?
            .with_intra_threads(threads)
            .map_err(|e| e.to_string())?
            .commit_from_file(&rec_path)
            .map_err(|e| format!("Failed loading rec.onnx: {e}"))?;

        Ok(Self {
            _env: env,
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

            let ox1 = ((b.x1 as f32 - prep.pad_px as f32) / prep.upscale_factor).max(0.0);
            let oy1 = ((b.y1 as f32 - prep.pad_px as f32) / prep.upscale_factor).max(0.0) + y_offset;
            let ox2 = ((b.x2 as f32 - prep.pad_px as f32) / prep.upscale_factor)
                .min(img.width() as f32);
            let oy2 = ((b.y2 as f32 - prep.pad_px as f32) / prep.upscale_factor)
                .min(img.height() as f32)
                + y_offset;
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
    ) -> Result<OcrResult, String> {
        let started = Instant::now();
        let (w, h) = img.dimensions();

        // For tall scrolling screenshots, slice into overlapping vertical tiles so DBNet never
        // shrinks text down to 1-2px unreadable smudges!
        let mut blocks = if h > 1600 && h > w.saturating_mul(2) {
            let tile_h = 1200u32;
            let overlap = 120u32;
            let step = tile_h - overlap;
            let mut merged: Vec<OcrTextBlock> = Vec::new();
            let mut y = 0u32;
            while y < h {
                let cur_h = tile_h.min(h - y);
                if let Ok(tile) = crop_rgba_buffer(img.as_raw(), w, h, 0, y as i32, w, cur_h) {
                    if let Ok(tile_blocks) = self.recognize_single_tile(&tile, y as f32) {
                        for blk in tile_blocks {
                            // Deduplicate blocks recognized twice inside the 120px overlap strip
                            let dup = merged.iter().any(|m| {
                                let dx = (m.bbox[0] - blk.bbox[0]).abs();
                                let dy = (m.bbox[1] - blk.bbox[1]).abs();
                                dx < 20.0 && dy < 14.0
                            });
                            if !dup {
                                merged.push(blk);
                            }
                        }
                    }
                }
                if y + cur_h >= h {
                    break;
                }
                y += step;
            }
            merged
        } else {
            self.recognize_single_tile(img, 0.0)?
        };

        let full_text = reconstruct_layout(&mut blocks, preserve_code_indent);

        Ok(OcrResult {
            full_text,
            blocks,
            elapsed_ms: started.elapsed().as_millis() as u64,
            engine: "ppocr-v5-onnx".to_string(),
            language: "vi-en".to_string(),
        })
    }
}

#[derive(Default)]
pub struct LocalOcrManager {
    sessions: Option<OnnxOcrSessions>,
}

impl LocalOcrManager {
    pub fn invalidate(&mut self) {
        self.sessions = None;
    }

    pub fn recognize(
        &mut self,
        models_dir: &Path,
        img: &RgbaImage,
        prefer_engine: &str,
        preserve_code_indent: bool,
    ) -> Result<OcrResult, String> {
        if prefer_engine != "winrt" {
            if self.sessions.is_none() {
                match OnnxOcrSessions::load(models_dir) {
                    Ok(loaded) => self.sessions = Some(loaded),
                    Err(err) => {
                        tracing::warn!("ONNX OCR unavailable ({err}); falling back to WinRT OCR");
                    }
                }
            }
            if let Some(ref mut sess) = self.sessions {
                match sess.recognize(img, preserve_code_indent) {
                    Ok(res) => return Ok(res),
                    Err(err) => {
                        tracing::warn!("ONNX OCR inference failed ({err}); falling back to WinRT OCR");
                    }
                }
            }
        }

        winrt_fallback::recognize_with_winrt(img, preserve_code_indent)
    }
}
