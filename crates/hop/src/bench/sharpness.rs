use hop_codec::BYTES_PER_PIXEL;

use crate::bench::reference::{self, CELL_HEIGHT, SCROLL_PERIOD};
use crate::frames::canvas::{Canvas, Size};

const WINDOW: usize = 8;
const C1: f64 = (0.01 * 255.0) * (0.01 * 255.0);
const C2: f64 = (0.03 * 255.0) * (0.03 * 255.0);
const REFERENCE_MATCH_PSNR_DB: f64 = 20.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sharpness {
    pub ssim: f64,
    pub mean_squared_error: f64,
    pub step: u32,
}

impl Sharpness {
    pub fn psnr_db(&self) -> Option<f64> {
        psnr_db(self.mean_squared_error)
    }
}

pub fn against_reference(canvas: &Canvas) -> Option<Sharpness> {
    let size = canvas.size();
    if size.width == 0 || size.height == 0 {
        return None;
    }
    let step = matching_step(canvas)?;
    let expected = reference::scrolled(size, step);
    Some(Sharpness {
        ssim: ssim(size, canvas.pixels(), &expected),
        mean_squared_error: mean_squared_error(canvas.pixels(), &expected),
        step,
    })
}

fn matching_step(canvas: &Canvas) -> Option<u32> {
    let size = canvas.size();
    let rows = (CELL_HEIGHT * 2).min(size.height);
    let row_bytes = size.width as usize * BYTES_PER_PIXEL;
    let stripe = canvas.pixels().get(..rows as usize * row_bytes)?;
    (0..SCROLL_PERIOD)
        .map(|step| {
            let expected: Vec<u8> = (0..rows)
                .flat_map(|y| reference::row(size.width, y, step))
                .collect();
            (step, mean_squared_error(stripe, &expected))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .filter(|(_, error)| psnr_db(*error).is_none_or(|db| db >= REFERENCE_MATCH_PSNR_DB))
        .map(|(step, _)| step)
}

pub fn psnr_db(mean_squared_error: f64) -> Option<f64> {
    (mean_squared_error > 0.0).then(|| 10.0 * (255.0 * 255.0 / mean_squared_error).log10())
}

pub fn mean_squared_error(seen: &[u8], expected: &[u8]) -> f64 {
    let seen = seen.as_chunks::<BYTES_PER_PIXEL>().0;
    let expected = expected.as_chunks::<BYTES_PER_PIXEL>().0;
    let channels = 3 * seen.len().min(expected.len()).max(1);
    let total: f64 = seen
        .iter()
        .zip(expected)
        .flat_map(|(a, b)| (0..3).map(move |channel| (a[channel], b[channel])))
        .map(|(a, b)| (f64::from(a) - f64::from(b)).powi(2))
        .sum();
    total / channels as f64
}

pub fn ssim(size: Size, seen: &[u8], expected: &[u8]) -> f64 {
    let (seen, expected) = (luma(seen), luma(expected));
    let width = size.width as usize;
    let windows_across = width / WINDOW;
    let windows_down = size.height as usize / WINDOW;
    let scores: Vec<f64> = (0..windows_down)
        .flat_map(|down| (0..windows_across).map(move |across| (down, across)))
        .map(|(down, across)| {
            let at = |plane: &[f64]| -> Vec<f64> {
                (0..WINDOW)
                    .flat_map(|dy| {
                        let start = (down * WINDOW + dy) * width + across * WINDOW;
                        plane
                            .get(start..start + WINDOW)
                            .unwrap_or_default()
                            .to_vec()
                    })
                    .collect()
            };
            window_ssim(&at(&seen), &at(&expected))
        })
        .collect();
    match scores.is_empty() {
        true => 1.0,
        false => scores.iter().sum::<f64>() / scores.len() as f64,
    }
}

fn luma(bytes: &[u8]) -> Vec<f64> {
    bytes
        .as_chunks::<BYTES_PER_PIXEL>()
        .0
        .iter()
        .map(|[blue, green, red, _]| {
            0.114 * f64::from(*blue) + 0.587 * f64::from(*green) + 0.299 * f64::from(*red)
        })
        .collect()
}

fn window_ssim(a: &[f64], b: &[f64]) -> f64 {
    let count = a.len().max(1) as f64;
    let mean_a = a.iter().sum::<f64>() / count;
    let mean_b = b.iter().sum::<f64>() / count;
    let variance_a = a.iter().map(|v| (v - mean_a).powi(2)).sum::<f64>() / count;
    let variance_b = b.iter().map(|v| (v - mean_b).powi(2)).sum::<f64>() / count;
    let covariance = a
        .iter()
        .zip(b)
        .map(|(x, y)| (x - mean_a) * (y - mean_b))
        .sum::<f64>()
        / count;
    ((2.0 * mean_a * mean_b + C1) * (2.0 * covariance + C2))
        / ((mean_a * mean_a + mean_b * mean_b + C1) * (variance_a + variance_b + C2))
}
