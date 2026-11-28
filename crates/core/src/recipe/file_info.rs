use anyhow::{Context, Result, ensure};
use std::{
    fs::{File, Metadata},
    io::{Read, Seek, SeekFrom},
    time::{SystemTime, UNIX_EPOCH},
};
use time::{Date, OffsetDateTime};
use zip::{ExtraField, ZipArchive};

#[derive(Clone, Copy, Default)]
pub(super) struct FileDates {
    pub created: Option<Date>,
    pub accessed: Option<Date>,
}

fn utc_date(nanos: i128) -> Option<Date> {
    OffsetDateTime::from_unix_timestamp_nanos(nanos)
        .ok()
        .map(|t| t.date())
}

fn system_date(stamp: SystemTime) -> Option<Date> {
    let nanos = match stamp.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_nanos() as i128,
        Err(e) => -(e.duration().as_nanos() as i128),
    };
    utc_date(nanos)
}

fn ntfs_date(ticks: u64) -> Option<Date> {
    // FILETIME counts 100 ns intervals since 1601. Zero denotes an unset field.
    (ticks != 0)
        .then(|| utc_date((i128::from(ticks) - 116_444_736_000_000_000) * 100))
        .flatten()
}

fn unix_date(raw: u32) -> Option<Date> {
    // The UT extra field stores signed 32-bit Unix seconds.
    OffsetDateTime::from_unix_timestamp(i64::from(raw as i32))
        .ok()
        .map(|t| t.date())
}

impl FileDates {
    pub fn from_metadata(meta: &Metadata) -> Self {
        Self {
            created: meta.created().ok().and_then(system_date),
            accessed: meta.accessed().ok().and_then(system_date),
        }
    }

    fn or(self, other: Self) -> Self {
        Self {
            created: self.created.or(other.created),
            accessed: self.accessed.or(other.accessed),
        }
    }

    pub fn from_zip(
        archive: &mut ZipArchive<&File>,
        index: usize,
        mut file: &File,
    ) -> Result<Self> {
        let central = archive.by_index_raw(index)?;
        let start = central.header_start();
        let len = central
            .data_start()
            .and_then(|end| end.checked_sub(start))
            .context("Ungültiger ZIP-Eintragskopf")?;
        // The central UT field omits access and creation times. Read just the
        // local header, using the same archive handle and the library's parser.
        file.seek(SeekFrom::Start(start))?;
        let mut header = file.take(len);
        let local = zip::read::read_zipfile_from_stream_with_compressed_size(
            &mut header,
            central.compressed_size(),
        )?
        .context("Lokaler ZIP-Eintragskopf fehlt")?;
        ensure!(
            local.name_raw() == central.name_raw(),
            "Abweichender Dateiname im lokalen ZIP-Eintragskopf"
        );
        let mut ntfs = Self::default();
        let mut unix = Self::default();
        for field in local.extra_data_fields().chain(central.extra_data_fields()) {
            match field {
                ExtraField::Ntfs(t) => {
                    ntfs = ntfs.or(Self {
                        created: ntfs_date(t.ctime()),
                        accessed: ntfs_date(t.atime()),
                    })
                }
                ExtraField::ExtendedTimestamp(t) => {
                    unix = unix.or(Self {
                        created: t.cr_time().and_then(unix_date),
                        accessed: t.ac_time().and_then(unix_date),
                    })
                }
                _ => (),
            }
        }
        Ok(ntfs.or(unix))
    }
}

// Exact decimal units make names independent of locale and rounding.
pub(super) fn decimal_size(bytes: usize, unit: usize) -> String {
    let whole = bytes / unit;
    let fraction = bytes % unit;
    if fraction == 0 {
        return whole.to_string();
    }
    let places = unit.ilog10() as usize;
    format!("{whole}.{fraction:0places$}")
        .trim_end_matches('0')
        .to_owned()
}

pub(super) fn auto_size(bytes: usize) -> String {
    // The largest supported input is 128 MiB.
    match bytes {
        0..1000 => format!("{bytes}B"),
        1000..1_000_000 => format!("{}kB", decimal_size(bytes, 1000)),
        _ => format!("{}MB", decimal_size(bytes, 1_000_000)),
    }
}
