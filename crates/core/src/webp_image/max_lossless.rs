use super::{Image, encode_bytes, verify};
use crate::{Candidate, Operation, Plan, media::check_cancel};
use anyhow::{Context, Result};
use serde::Serialize;
use std::sync::atomic::AtomicBool;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct WebpSettings {
    pub method: u8,
    /// Lossless compression effort, independent of lossy image quality.
    pub effort: u8,
}

pub(super) const THOROUGH: WebpSettings = WebpSettings {
    method: 6,
    effort: 75,
};

// Order is significant. The first encoding wins ties.
pub(crate) const SETTINGS: [WebpSettings; 2] = [
    THOROUGH,
    WebpSettings {
        method: 1,
        effort: 100,
    },
];

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct WebpAttempt {
    #[serde(flatten)]
    pub settings: WebpSettings,
    pub output_bytes: usize,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct WebpSelection {
    pub attempts: usize,
    pub candidates: Vec<WebpAttempt>,
    /// Additional savings over the first attempt, with the same original-copy rule.
    pub saved_vs_thorough_bytes: usize,
    /// None means the input bitstream was kept.
    pub selected: Option<WebpSettings>,
    pub reason: &'static str,
}

pub(crate) fn select(
    image: &Image,
    plan: &Plan,
    source: &[u8],
    cancelled: &AtomicBool,
) -> Result<(Candidate, WebpSelection)> {
    check_cancel(cancelled)?;
    let original_size = if plan.operation == Operation::OptimizeWebpLossless {
        if image.source_is_vp8 {
            let reason = "existing_lossy_bitstream";
            return Ok((
                Candidate::Original(reason),
                WebpSelection {
                    attempts: 0,
                    candidates: Vec::new(),
                    saved_vs_thorough_bytes: 0,
                    selected: None,
                    reason,
                },
            ));
        }
        Some(plan.apply_copyright(source)?.len())
    } else {
        None
    };
    compare(original_size, cancelled, |settings| {
        let bytes = encode_bytes(image, settings, None)?;
        verify(image, &bytes, None)?;
        plan.finish_encoded(bytes)
    })
}

fn compare(
    original_size: Option<usize>,
    cancelled: &AtomicBool,
    mut encode: impl FnMut(WebpSettings) -> Result<Vec<u8>>,
) -> Result<(Candidate, WebpSelection)> {
    let mut candidates = Vec::with_capacity(SETTINGS.len());
    let mut best: Option<(WebpSettings, Vec<u8>)> = None;
    for settings in SETTINGS {
        check_cancel(cancelled)?;
        let bytes = encode(settings).with_context(|| {
            format!(
                "WebP-Versuch mit Methode {} und Aufwand {}",
                settings.method, settings.effort
            )
        })?;
        candidates.push(WebpAttempt {
            settings,
            output_bytes: bytes.len(),
        });
        if best
            .as_ref()
            .is_none_or(|(_, previous)| bytes.len() < previous.len())
        {
            best = Some((settings, bytes));
        }
    }
    check_cancel(cancelled)?;
    let (settings, bytes) = best.context("WebP-Vergleich ohne Ergebnis")?;
    let mut selection = WebpSelection {
        attempts: candidates.len(),
        saved_vs_thorough_bytes: candidates[0]
            .output_bytes
            .min(original_size.unwrap_or(usize::MAX))
            .saturating_sub(bytes.len()),
        reason: if candidates[0].output_bytes == candidates[1].output_bytes {
            "tie_prefer_thorough"
        } else {
            "smallest_verified"
        },
        candidates,
        selected: Some(settings),
    };
    let candidate = match original_size {
        Some(size) if bytes.len() >= size => {
            selection.reason = "no_savings";
            selection.selected = None;
            Candidate::Original(selection.reason)
        }
        Some(_) => Candidate::Smaller(bytes),
        None => Candidate::Encoded(bytes),
    };
    Ok((candidate, selection))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    #[test]
    fn smaller_verified_encoding_wins_and_ties_keep_thorough() -> Result<()> {
        let cancel = AtomicBool::new(false);
        for (first, second, winner) in [(2, 1, 1), (2, 2, 0), (1, 2, 0)] {
            let (out, report) = compare(None, &cancel, |s| {
                Ok(vec![
                    s.method;
                    if s == SETTINGS[0] { first } else { second }
                ])
            })?;
            assert!(
                matches!(out, Candidate::Encoded(bytes) if bytes == vec![SETTINGS[winner].method; first.min(second)])
            );
            assert_eq!(report.selected, Some(SETTINGS[winner]));
            assert_eq!(report.attempts, 2);
            assert_eq!(report.saved_vs_thorough_bytes, first.saturating_sub(second));
            assert_eq!(report.reason == "tie_prefer_thorough", first == second);
        }
        Ok(())
    }

    #[test]
    fn savings_respect_original_size() -> Result<()> {
        for (original, saved) in [(12, 4), (8, 2), (5, 0)] {
            let (_, selection) = compare(Some(original), &AtomicBool::new(false), |s| {
                Ok(vec![0; if s == SETTINGS[0] { 10 } else { 6 }])
            })?;
            assert_eq!(selection.saved_vs_thorough_bytes, saved);
            assert_eq!(selection.selected.is_none(), original <= 6);
        }
        Ok(())
    }

    #[test]
    fn cancellation_and_failed_verification_never_fall_back_to_first_candidate() {
        let cancel = AtomicBool::new(false);
        let mut calls = 0;
        let result = compare(None, &cancel, |_| {
            calls += 1;
            cancel.store(true, Ordering::Release);
            Ok(vec![1])
        });
        assert_eq!(calls, 1);
        assert!(result.is_err_and(|e| e.is::<crate::media::Cancelled>()));

        cancel.store(false, Ordering::Release);
        let result = compare(Some(1), &cancel, |settings| {
            anyhow::ensure!(settings == SETTINGS[0], "Prüffehler");
            Ok(vec![1])
        });
        let Err(error) = result else {
            panic!("Prüffehler wurde unterdrückt")
        };
        assert!(format!("{error:#}").contains("Aufwand 100: Prüffehler"));
    }
}
