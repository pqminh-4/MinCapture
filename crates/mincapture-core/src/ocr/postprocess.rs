use image::{GrayImage, Luma};
use imageproc::contours::{find_contours, BorderType};

use crate::ocr::OcrTextBlock;

#[derive(Debug, Clone)]
pub struct DetectedBox {
    /// Coordinates in the working (padded + upscaled) image
    pub x1: u32,
    pub y1: u32,
    pub x2: u32,
    pub y2: u32,
    pub score: f32,
}

/// Converts DBNet probability map `[1, 1, H, W]` into expanded bounding boxes on `working_image`.
pub fn extract_dbnet_boxes(
    prob_map: &[f32],
    map_w: usize,
    map_h: usize,
    scale_x: f32,
    scale_y: f32,
    work_w: u32,
    work_h: u32,
) -> Vec<DetectedBox> {
    if map_w == 0 || map_h == 0 || prob_map.len() < map_w.saturating_mul(map_h) {
        return Vec::new();
    }

    let thresh = 0.30_f32;
    let box_thresh = 0.50_f32;

    let mut mask = GrayImage::new(map_w as u32, map_h as u32);
    for y in 0..map_h {
        for x in 0..map_w {
            let v = prob_map[y * map_w + x];
            mask.put_pixel(x as u32, y as u32, Luma([if v > thresh { 255 } else { 0 }]));
        }
    }

    let contours = find_contours::<u32>(&mask);
    let mut boxes = Vec::new();

    for contour in contours {
        // Ignore inner hole contours to avoid bogus nested OCR crops
        if contour.border_type != BorderType::Outer || contour.points.len() < 4 {
            continue;
        }
        let mut min_x = u32::MAX;
        let mut min_y = u32::MAX;
        let mut max_x = 0u32;
        let mut max_y = 0u32;
        for pt in &contour.points {
            min_x = min_x.min(pt.x);
            min_y = min_y.min(pt.y);
            max_x = max_x.max(pt.x);
            max_y = max_y.max(pt.y);
        }

        let bw = max_x.saturating_sub(min_x);
        let bh = max_y.saturating_sub(min_y);
        if bw < 3 || bh < 3 {
            continue;
        }

        // Compute mean probability over foreground pixels inside the box
        let mut score_sum = 0.0_f32;
        let mut fg_count = 0u32;
        let y_end = max_y.min((map_h - 1) as u32);
        let x_end = max_x.min((map_w - 1) as u32);
        for y in min_y..=y_end {
            for x in min_x..=x_end {
                let p = prob_map[y as usize * map_w + x as usize];
                if p > thresh {
                    score_sum += p;
                    fg_count += 1;
                }
            }
        }
        let mean_score = score_sum / fg_count.max(1) as f32;
        if mean_score < box_thresh {
            continue;
        }

        // DBNet unclip formula D = (Area * unclip_ratio) / Perimeter with generous vertical pad
        // so stacked Vietnamese diacritics (ệ, ự, ở, ắ) and first/last glyphs are never clipped!
        let bw_f = (bw + 1) as f32;
        let bh_f = (bh + 1) as f32;
        let area = bw_f * bh_f;
        let perimeter = 2.0 * (bw_f + bh_f);
        let unclip_d = (area * 1.55) / perimeter.max(1.0);
        let pad_y = unclip_d.max(bh_f * 0.52).max(3.0) * scale_y;
        let pad_x = unclip_d.max(bh_f * 0.45).max(3.5) * scale_x;

        let x1 = ((min_x as f32 * scale_x) - pad_x).max(0.0) as u32;
        let y1 = ((min_y as f32 * scale_y) - pad_y).max(0.0) as u32;
        let x2 = (((max_x + 1) as f32 * scale_x) + pad_x).min(work_w as f32) as u32;
        let y2 = (((max_y + 1) as f32 * scale_y) + pad_y).min(work_h as f32) as u32;

        if x2 > x1 + 4 && y2 > y1 + 4 {
            boxes.push(DetectedBox {
                x1,
                y1,
                x2,
                y2,
                score: mean_score,
            });
        }
    }

    // Deduplicate overlapping nested boxes (u64 avoids overflow on very large images)
    boxes.sort_by(|a, b| {
        let area_a = (a.x2 - a.x1) as u64 * (a.y2 - a.y1) as u64;
        let area_b = (b.x2 - b.x1) as u64 * (b.y2 - b.y1) as u64;
        area_b.cmp(&area_a)
    });

    let mut filtered: Vec<DetectedBox> = Vec::new();
    for b in boxes {
        let nested = filtered.iter().any(|outer| {
            b.x1 >= outer.x1.saturating_sub(2)
                && b.y1 >= outer.y1.saturating_sub(2)
                && b.x2 <= outer.x2 + 2
                && b.y2 <= outer.y2 + 2
        });
        if !nested {
            filtered.push(b);
        }
    }

    filtered
}

/// Greedy CTC decoding for `[1, T, C]` PaddleOCR recognizer logits.
/// Handles both `C == dict.len() + 1` and `C == dict.len() + 2` (trailing space token).
pub fn decode_ctc_logits(
    logits: &[f32],
    timesteps: usize,
    num_classes: usize,
    dict: &[String],
) -> (String, f32) {
    if timesteps == 0 || num_classes == 0 || logits.len() < timesteps.saturating_mul(num_classes) {
        return (String::new(), 0.0);
    }

    let has_trailing_space = num_classes >= dict.len() + 2;
    let space_idx = dict.len() + 1;

    let mut text = String::new();
    let mut conf_sum = 0.0_f32;
    let mut conf_count = 0u32;
    let mut prev_idx: usize = 0;

    for t in 0..timesteps {
        let row = &logits[t * num_classes..(t + 1) * num_classes];
        let mut best_idx = 0usize;
        let mut best_val = f32::NEG_INFINITY;
        let mut row_sum = 0.0_f32;
        let mut all_unit = true;
        for (c, &val) in row.iter().enumerate() {
            if !val.is_finite() {
                all_unit = false;
                continue;
            }
            if val < -1e-4 || val > 1.0 + 1e-4 {
                all_unit = false;
            }
            row_sum += val;
            if val > best_val {
                best_val = val;
                best_idx = c;
            }
        }

        if best_val.is_finite() && best_idx != 0 && best_idx != prev_idx {
            // Only treat row as pre-normalized softmax probabilities if all entries lie in [0,1]
            // and sum close to 1.0; otherwise compute exact softmax from raw logits!
            let prob = if all_unit && row_sum.is_finite() && (row_sum - 1.0).abs() < 0.08 {
                best_val.clamp(0.0, 1.0)
            } else {
                let mut denom = 0.0_f32;
                for &v in row {
                    if v.is_finite() {
                        denom += (v - best_val).exp();
                    }
                }
                if denom.is_finite() && denom > 1e-6 {
                    (1.0 / denom).clamp(0.0, 1.0)
                } else {
                    0.0
                }
            };

            if best_idx <= dict.len() {
                text.push_str(&dict[best_idx - 1]);
                conf_sum += prob;
                conf_count += 1;
            } else if has_trailing_space && best_idx == space_idx {
                text.push(' ');
                conf_sum += prob;
                conf_count += 1;
            }
        }
        prev_idx = best_idx;
    }

    let avg_conf = if conf_count > 0 {
        conf_sum / conf_count as f32
    } else {
        0.0
    };
    (text.trim().to_string(), avg_conf)
}

/// Groups recognized text blocks into reading-order lines, inserting paragraph breaks and
/// optionally preserving indentation for code screenshots.
pub fn reconstruct_layout(blocks: &mut Vec<OcrTextBlock>, preserve_code_indent: bool) -> String {
    if blocks.is_empty() {
        return String::new();
    }

    blocks.sort_by(|a, b| {
        let ay = a.bbox[1] + a.bbox[3] * 0.5;
        let by = b.bbox[1] + b.bbox[3] * 0.5;
        ay.total_cmp(&by)
    });

    // Cluster into horizontal lines
    let mut lines: Vec<Vec<OcrTextBlock>> = Vec::new();
    for blk in blocks.iter().cloned() {
        let cy = blk.bbox[1] + blk.bbox[3] * 0.5;
        let mut placed = false;
        for line in &mut lines {
            let ref_blk = &line[0];
            let ref_cy = ref_blk.bbox[1] + ref_blk.bbox[3] * 0.5;
            let tol = (ref_blk.bbox[3].max(blk.bbox[3]) * 0.55).max(8.0);
            if (cy - ref_cy).abs() <= tol {
                line.push(blk.clone());
                placed = true;
                break;
            }
        }
        if !placed {
            lines.push(vec![blk]);
        }
    }

    // Sort items within each line left-to-right, and lines top-to-bottom by true min-Y of line
    for line in &mut lines {
        line.sort_by(|a, b| a.bbox[0].total_cmp(&b.bbox[0]));
    }
    let line_top = |line: &[OcrTextBlock]| -> f32 {
        line.iter()
            .map(|b| b.bbox[1])
            .fold(f32::INFINITY, f32::min)
    };
    lines.sort_by(|a, b| line_top(a).total_cmp(&line_top(b)));

    let mut ordered_blocks = Vec::with_capacity(blocks.len());
    for line in &lines {
        ordered_blocks.extend(line.iter().cloned());
    }
    *blocks = ordered_blocks;

    let min_x = lines
        .iter()
        .map(|l| l[0].bbox[0])
        .fold(f32::INFINITY, f32::min);
    let avg_char_w = {
        let mut total_w = 0.0_f32;
        let mut total_c = 0usize;
        for b in blocks.iter() {
            let c = b.text.chars().count();
            if c > 0 {
                total_w += b.bbox[2];
                total_c += c;
            }
        }
        if total_c > 0 {
            (total_w / total_c as f32).clamp(5.0, 24.0)
        } else {
            8.0
        }
    };

    let mut out_lines: Vec<String> = Vec::with_capacity(lines.len());
    let mut prev_bottom: Option<f32> = None;
    let mut prev_h: f32 = 16.0;

    for line in &lines {
        let top = line_top(line);
        let bottom = line
            .iter()
            .map(|b| b.bbox[1] + b.bbox[3])
            .fold(top, f32::max);
        let h = (bottom - top).max(10.0);

        if let Some(pb) = prev_bottom {
            if top - pb > prev_h * 1.45 {
                out_lines.push(String::new());
            }
        }

        let mut line_str = String::new();
        if preserve_code_indent {
            let indent_px = (line[0].bbox[0] - min_x).max(0.0);
            let spaces = ((indent_px / avg_char_w).round() as usize).min(24);
            if spaces >= 2 {
                line_str.push_str(&" ".repeat(spaces));
            }
        }

        for (idx, blk) in line.iter().enumerate() {
            if idx > 0 {
                let prev = &line[idx - 1];
                let gap = (blk.bbox[0] - (prev.bbox[0] + prev.bbox[2])).max(0.0);
                let sp = if gap > avg_char_w * 2.2 {
                    ((gap / avg_char_w).round() as usize).clamp(1, 8)
                } else {
                    1
                };
                line_str.push_str(&" ".repeat(sp));
            }
            line_str.push_str(&blk.text);
        }

        out_lines.push(line_str);
        prev_bottom = Some(bottom);
        prev_h = h;
    }

    out_lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dbnet_box_extractor_never_panics_on_empty_or_short_maps() {
        assert!(extract_dbnet_boxes(&[], 0, 0, 1.0, 1.0, 100, 100).is_empty());
        assert!(extract_dbnet_boxes(&[0.9, 0.9], 10, 10, 1.0, 1.0, 100, 100).is_empty());
    }

    #[test]
    fn ctc_decoder_handles_duplicates_blanks_and_vietnamese() {
        let dict: Vec<String> = vec!["đ", "a", "n", "g"]
            .into_iter()
            .map(String::from)
            .collect();
        // Pre-normalized probabilities summing to 1.0
        let seq = [1usize, 1, 0, 2, 3, 4, 5, 2];
        let mut logits = vec![0.01_f32; seq.len() * 6];
        for (t, &cls) in seq.iter().enumerate() {
            logits[t * 6 + cls] = 0.95;
        }
        let (decoded, conf) = decode_ctc_logits(&logits, seq.len(), 6, &dict);
        assert_eq!(decoded, "đang a");
        assert!(conf > 0.9);
    }

    #[test]
    fn reconstruct_layout_preserves_code_indentation() {
        let make = |text: &str, x: f32, y: f32, w: f32| OcrTextBlock {
            text: text.to_string(),
            confidence: 0.99,
            polygon: [[x, y], [x + w, y], [x + w, y + 18.0], [x, y + 18.0]],
            bbox: [x, y, w, 18.0],
        };
        let mut blocks = vec![
            make("return x;", 40.0, 26.0, 72.0),
            make("fn demo() {", 8.0, 4.0, 88.0),
            make("}", 8.0, 48.0, 8.0),
        ];
        let out = reconstruct_layout(&mut blocks, true);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines[0], "fn demo() {");
        assert!(lines[1].starts_with("    return x;") || lines[1].starts_with("   return x;"));
        assert_eq!(lines[2], "}");
    }
}
