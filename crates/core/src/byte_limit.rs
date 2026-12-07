use anyhow::Result;
use serde::Serialize;

#[derive(Serialize)]
pub struct ByteLimitReport {
    pub max_bytes: u64,
    pub min_quality: u8,
    pub max_quality: u8,
    pub tested: usize,
    pub smallest_bytes: usize,
    pub smallest_quality: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected_quality: Option<u8>,
}

/// Start with the maximum quality, then narrow the remaining integer range.
/// Encoded sizes can be non-monotonic. Report only qualities actually measured.
pub(crate) fn search(
    max_bytes: u64,
    min_quality: u8,
    max_quality: u8,
    mut encode: impl FnMut(u8) -> Result<Vec<u8>>,
) -> Result<(ByteLimitReport, Option<Vec<u8>>)> {
    let mut report = ByteLimitReport {
        max_bytes,
        min_quality,
        max_quality,
        tested: 0,
        smallest_bytes: usize::MAX,
        smallest_quality: max_quality,
        selected_quality: None,
    };
    let mut selected = None;
    let (mut low, mut high) = (min_quality, max_quality);
    let mut quality = high;
    loop {
        let bytes = encode(quality)?;
        report.tested += 1;
        if bytes.len() < report.smallest_bytes {
            report.smallest_bytes = bytes.len();
            report.smallest_quality = quality;
        }
        if bytes.len() as u64 <= max_bytes {
            report.selected_quality = Some(quality);
            selected = Some(bytes);
            if quality == high {
                break;
            }
            low = quality + 1;
        } else {
            if quality == low {
                break;
            }
            high = quality - 1;
        }
        quality = low + (high - low) / 2;
    }
    Ok((report, selected))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_limit_is_inclusive_and_one_byte_over_is_rejected() -> Result<()> {
        for (size, fits) in [(500_000, true), (500_001, false)] {
            let (report, output) = search(500_000, 75, 75, |_| Ok(vec![0; size]))?;
            assert_eq!(report.tested, 1);
            assert_eq!(report.smallest_bytes, size);
            assert_eq!(report.selected_quality, fits.then_some(75));
            assert_eq!(output.is_some(), fits);
        }
        Ok(())
    }

    #[test]
    fn nonmonotone_sizes_report_the_highest_tested_fit_and_actual_smallest() -> Result<()> {
        for limit in [1, 23, 1000] {
            let mut tests = Vec::new();
            let (report, output) = search(limit, 0, 100, |quality| {
                let size = 8 + (usize::from(quality) ^ 13);
                tests.push((quality, size));
                Ok(vec![quality; size])
            })?;
            let min = tests.iter().map(|(_, size)| *size).min().unwrap();
            let best = tests
                .iter()
                .copied()
                .filter(|(_, s)| *s as u64 <= limit)
                .max();
            assert_eq!(report.smallest_bytes, min);
            assert!(tests.contains(&(report.smallest_quality, min)));
            assert_eq!(report.selected_quality, best.map(|(q, _)| q));
            assert_eq!(output, best.map(|(q, n)| vec![q; n]));
            tests.sort();
            tests.dedup();
            assert_eq!(report.tested, tests.len());
            assert!(tests.len() <= 8);
        }
        Ok(())
    }
}
