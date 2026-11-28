//! Compatibility encoding for an ICC stream which libjxl compressed too densely.
//! Only operates on containers just produced by our encoder.
use anyhow::{Context, Result, bail, ensure};
use bitstream_io::{BitWrite, BitWriter, LittleEndian};
use jxl_bitstream::Bitstream;
use jxl_coding::Decoder;
use jxl_oxide::ImageHeader;
use jxl_oxide_common::Bundle;
use std::ops::Range;

use super::decoder;

pub(super) fn ensure_readable(container: &mut Vec<u8>) -> Result<()> {
    // libjxl writes the complete image header into jxlc or the first jxlp.
    // Keep the partial codestream counters, metadata boxes and frame data intact.
    let mut offset = 0;
    while let Some(header) = container.get(offset..offset + 8) {
        let size = u32::from_be_bytes(header[..4].try_into()?) as usize;
        ensure!(
            (8..=container.len() - offset).contains(&size),
            "Ungültige Box im erzeugten JPEG XL"
        );
        let prefix = match &header[4..] {
            b"jxlc" => 8,
            b"jxlp" => 12,
            _ => {
                offset += size;
                continue;
            }
        };
        let start = offset + prefix;
        let stream = container
            .get(start..offset + size)
            .context("JPEG-XL-Bildkopf fehlt")?;
        if let Some((range, encoded)) = compatible_icc(stream)? {
            let new_size = u32::try_from(size - range.len() + encoded.len())?;
            container.splice(start + range.start..start + range.end, encoded);
            container[offset..offset + 4].copy_from_slice(&new_size.to_be_bytes());
        }
        return decoder::check_color_header(container);
    }
    bail!("JPEG-XL-Datenstrom für das ICC-Profil fehlt")
}

fn compatible_icc(stream: &[u8]) -> Result<Option<(Range<usize>, Vec<u8>)>> {
    let mut bits = Bitstream::new(stream);
    let header = ImageHeader::parse(&mut bits, ())?;
    if !header.metadata.colour_encoding.want_icc() {
        return Ok(None);
    }

    // Preserve the existing size field and any other header bits sharing its last byte.
    let icc_start = bits.num_read_bits();
    let count = usize::try_from(bits.read_u64()?)?;
    const CHECKPOINT: usize = 65536;
    if count <= CHECKPOINT {
        return Ok(None);
    }
    ensure!(
        count <= 1 << 28,
        "JPEG-XL-ICC-Daten überschreiten das Formatlimit"
    );
    let start_bit = bits.num_read_bits();
    let mut symbols = Decoder::parse(&mut bits, 41)?;
    symbols.begin(&mut bits)?;
    let mut predicted = Vec::with_capacity(CHECKPOINT);
    let mut needs_literals = false;
    let last_checkpoint = (count - 1) / CHECKPOINT * CHECKPOINT;
    for i in 0..count {
        // libjxl checks the consumed bits at every 64 KiB boundary, before
        // decoding the next byte. A later high-entropy suffix cannot offset it.
        if !needs_literals && i != 0 && i % CHECKPOINT == 0 {
            let consumed_bits = bits.num_read_bits() - icc_start;
            if consumed_bits >= last_checkpoint / 32 {
                // Even a run using no more input bits would fit at every remaining checkpoint.
                return Ok(None);
            }
            needs_literals = i / 32 > consumed_bits;
        }
        let context = if i <= 128 {
            0
        } else {
            icc_context(predicted[i - 1], predicted[i - 2])
        };
        predicted.push(u8::try_from(symbols.read_varint(&mut bits, context)?)?);
    }
    symbols.finalize()?;
    debug_assert!(needs_literals); // otherwise the last checkpoint returned above
    bits.zero_pad_to_byte()?;
    let range = start_bit / 8..bits.num_read_bits() / 8;
    let mut encoded = Vec::new();
    let mut writer = BitWriter::endian(&mut encoded, LittleEndian);
    let keep = (start_bit % 8) as u32;
    writer.write_var(keep, stream[range.start] & ((1 << keep) - 1))?;
    write_literal_table(&mut writer)?;
    for byte in predicted {
        if byte == 0 {
            writer.write_bit(false)?;
        } else {
            // HybridUint(0,0,0): token 1+k carries the k low bits after the leading 1.
            let k = byte.ilog2();
            let code = 8 + k as u8;
            writer.write::<4, _>(code.reverse_bits() >> 4)?;
            writer.write_var(k, byte ^ (1 << k))?;
        }
    }
    writer.byte_align()?;
    Ok(Some((range, encoded)))
}

// The two preceding bytes select the JPEG XL ICC entropy context.
// The first 129 positions always use context zero.
fn icc_context(previous: u8, earlier: u8) -> u32 {
    let first = match previous {
        b'a'..=b'z' | b'A'..=b'Z' => 0,
        b'0'..=b'9' | b'.' | b',' => 1,
        0 => 2,
        1 => 3,
        2..=15 => 4,
        241..=254 => 5,
        255 => 6,
        _ => 7,
    };
    let second = match earlier {
        b'a'..=b'z' | b'A'..=b'Z' => 0,
        b'0'..=b'9' | b'.' | b',' => 1,
        0..=15 => 2,
        241..=255 => 3,
        _ => 4,
    };
    1 + first + 8 * second
}

// JPEG XL prefix code with one histogram for all 41 ICC contexts. Zero costs
// one bit; each other byte costs 4..11. Every prefix therefore stays within
// the reference decoder's expansion limit, including long runs in the middle.
fn write_literal_table(writer: &mut impl BitWrite) -> std::io::Result<()> {
    writer.write_bit(false)?; // LZ77 disabled
    writer.write_bit(true)?; // simple context map
    writer.write::<2, _>(0u8)?; // zero index bits: all contexts use histogram 0
    writer.write_bit(true)?; // prefix coding
    writer.write::<4, _>(0u8)?; // HybridUint split exponent 0
    writer.write_bit(true)?; // alphabet size = 1 + 2^3 + 0 = 9 tokens
    writer.write::<4, _>(3u8)?;
    writer.write::<3, _>(0u8)?;
    writer.write::<2, _>(0u8)?; // complex prefix tree, no skipped lengths
    // Code-length alphabet in Brotli order 1,2,3,4: lengths 1,0,0,1.
    writer.write::<4, _>(7u8)?;
    writer.write::<2, _>(0u8)?;
    writer.write::<2, _>(0u8)?;
    writer.write::<4, _>(7u8)?;
    // Token zero has length 1; the other eight tokens have length 4.
    writer.write_bit(false)?;
    writer.write::<8, _>(0xffu8)
}
