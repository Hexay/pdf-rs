//! TrueTypeFont.create_unicode_map.
use super::MAX_CID;
use crate::error::{PdfError, Result};

const STRUCT_ERROR: PdfError = PdfError::Raises("struct.error");
const MAX_CHAR: u32 = 0x10_FFFF;
/// Mappings and segments after which the original would run for minutes.
const MAX_WORK: usize = 1 << 24;
const ABSENT: u32 = u32::MAX;

/// `cid2unichr` of the resulting FileUnicodeMap, as code points (surrogates included).
#[derive(Debug, Default)]
pub struct GidToChar(Vec<u32>);

impl GidToChar {
    pub fn get(&self, gid: i64) -> Option<u32> {
        self.0.get(usize::try_from(gid).ok()?).copied().filter(|&c| c != ABSENT)
    }

    fn add(&mut self, gid: i64, char: u32) {
        if !(0..=MAX_CID).contains(&gid) {
            return;
        }
        let gid = gid as usize;
        if self.0.len() <= gid {
            self.0.resize(gid + 1, ABSENT);
        }
        // FileUnicodeMap.add_cid2unichr: a non-breaking space never replaces a space.
        if char != 0xA0 || self.0[gid] != 0x20 {
            self.0[gid] = char;
        }
    }
}

/// `char2gid`: iterates in insertion order, and an updated key keeps its place.
#[derive(Default)]
struct CharToGid {
    entries: Vec<(u32, i64)>,
    index: Vec<u32>,
    work: usize,
}

impl CharToGid {
    fn reserve_work(&mut self, n: usize) -> Result<()> {
        self.work = self.work.saturating_add(n);
        if self.work > MAX_WORK {
            return Err(PdfError::Unsupported("oversized TrueType cmap"));
        }
        Ok(())
    }

    fn set(&mut self, char: u32, gid: i64) -> Result<()> {
        if char > MAX_CHAR {
            // chr() fails on it once the map is complete.
            return Err(PdfError::Raises("ValueError"));
        }
        let c = char as usize;
        if self.index.len() <= c {
            self.index.resize(c + 1, ABSENT);
        }
        if self.index[c] == ABSENT {
            self.index[c] = self.entries.len() as u32;
            self.entries.push((char, gid));
        } else {
            self.entries[self.index[c] as usize].1 = gid;
        }
        Ok(())
    }
}

/// BytesIO: reads past the end are short, and only `struct.unpack` minds.
struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn read(&mut self, n: usize) -> &'a [u8] {
        let start = self.pos.min(self.data.len());
        let end = start.saturating_add(n).min(self.data.len());
        self.pos += end - start;
        &self.data[start..end]
    }

    fn exact(&mut self, n: usize) -> Result<&'a [u8]> {
        let bytes = self.read(n);
        if bytes.len() == n { Ok(bytes) } else { Err(STRUCT_ERROR) }
    }

    fn u16(&mut self) -> Result<u16> {
        let b = self.exact(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Result<u32> {
        let b = self.exact(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// `struct.unpack(f">{n}H", fp.read(2 * n))`
    fn u16s(&mut self, n: usize) -> Result<impl Iterator<Item = u16> + use<'a>> {
        let bytes = self.exact(n.saturating_mul(2))?;
        Ok(bytes.chunks_exact(2).map(|b| u16::from_be_bytes([b[0], b[1]])))
    }
}

/// Offset of the `cmap` table; a truncated table directory keeps the entries read so far.
fn cmap_offset(data: &[u8]) -> Option<usize> {
    let ntables = u16::from_be_bytes([*data.get(4)?, *data.get(5)?]) as usize;
    let records = data.get(12..)?.chunks_exact(16).take(ntables);
    let record = records.filter(|r| &r[..4] == b"cmap").last()?;
    Some(u32::from_be_bytes([record[8], record[9], record[10], record[11]]) as usize)
}

/// Ok(None) is CMapNotFound.
pub fn create_unicode_map(data: &[u8]) -> Result<Option<GidToChar>> {
    let Some(base) = cmap_offset(data) else { return Ok(None) };
    let mut fp = Reader { data, pos: base };
    fp.u16()?;
    let nsubtables = fp.u16()? as usize;
    let subtables = fp.exact(nsubtables * 8)?;
    let mut map = CharToGid::default();
    for record in subtables.chunks_exact(8) {
        let platform = u16::from_be_bytes([record[0], record[1]]);
        let encoding = u16::from_be_bytes([record[2], record[3]]);
        let offset = u32::from_be_bytes([record[4], record[5], record[6], record[7]]) as usize;
        if !(platform == 0 || (platform == 3 && matches!(encoding, 1 | 10))) {
            continue;
        }
        fp.pos = base + offset;
        match fp.u16()? {
            0 => format_0(&mut fp, &mut map)?,
            2 => format_2(&mut fp, &mut map)?,
            4 => format_4(&mut fp, &mut map)?,
            6 => format_6(&mut fp, &mut map)?,
            10 => format_10(&mut fp, &mut map)?,
            12 => format_12(&mut fp, &mut map)?,
            _ => return Err(PdfError::Raises("AssertionError")),
        }
    }
    if map.entries.is_empty() {
        return Ok(None);
    }
    let mut result = GidToChar::default();
    for (char, gid) in map.entries {
        result.add(gid, char);
    }
    Ok(Some(result))
}

fn format_0(fp: &mut Reader<'_>, map: &mut CharToGid) -> Result<()> {
    fp.exact(4)?;
    map.reserve_work(256)?;
    for (char, &gid) in fp.exact(256)?.iter().enumerate() {
        map.set(char as u32, i64::from(gid))?;
    }
    Ok(())
}

fn format_2(fp: &mut Reader<'_>, map: &mut CharToGid) -> Result<()> {
    fp.exact(4)?;
    let mut firstbytes = [0u32; 8192];
    let mut nhdrs = 0;
    for (i, k) in fp.u16s(256)?.enumerate() {
        firstbytes[usize::from(k / 8)] = i as u32;
        nhdrs = nhdrs.max(usize::from(k / 8) + 1);
    }
    let headers_at = fp.pos;
    let headers = fp.exact(nhdrs * 8)?;
    map.reserve_work(nhdrs)?;
    for (i, h) in headers.chunks_exact(8).enumerate() {
        let field = |at: usize| u16::from_be_bytes([h[at], h[at + 1]]);
        let (firstcode, entcount, delta) = (field(0), field(2), field(4) as i16);
        if entcount == 0 {
            continue;
        }
        let first = u32::from(firstcode) + (firstbytes[i] << 8);
        fp.pos = headers_at + i * 8 + 6 + usize::from(field(6));
        map.reserve_work(usize::from(entcount))?;
        for (c, gid) in fp.u16s(usize::from(entcount))?.enumerate() {
            let delta = if gid != 0 { i64::from(delta) } else { 0 };
            map.set(first + c as u32, i64::from(gid) + delta)?;
        }
    }
    Ok(())
}

fn format_4(fp: &mut Reader<'_>, map: &mut CharToGid) -> Result<()> {
    fp.exact(4)?;
    let segcount = usize::from(fp.u16()? / 2);
    fp.exact(6)?;
    let ends = fp.u16s(segcount)?;
    fp.read(2);
    let starts = fp.u16s(segcount)?;
    let deltas = fp.u16s(segcount)?;
    let pos = fp.pos;
    let range_offsets = fp.u16s(segcount)?;
    map.reserve_work(segcount)?;
    for (((end, start), delta), range_offset) in ends.zip(starts).zip(deltas).zip(range_offsets) {
        if end < start {
            continue;
        }
        let count = usize::from(end - start) + 1;
        map.reserve_work(count)?;
        if range_offset != 0 {
            // The original measures from the start of the array, not from this segment's entry.
            fp.pos = pos + usize::from(range_offset);
            for (c, b) in (start..=end).zip(fp.u16s(count)?) {
                map.set(u32::from(c), i64::from(b.wrapping_add(delta)))?;
            }
        } else {
            for c in start..=end {
                map.set(u32::from(c), i64::from(c.wrapping_add(delta)))?;
            }
        }
    }
    Ok(())
}

fn format_6(fp: &mut Reader<'_>, map: &mut CharToGid) -> Result<()> {
    fp.exact(4)?;
    let first = u32::from(fp.u16()?);
    let count = usize::from(fp.u16()?);
    set_run(fp, map, first, count)
}

fn format_10(fp: &mut Reader<'_>, map: &mut CharToGid) -> Result<()> {
    fp.exact(10)?;
    let first = fp.u32()?;
    let count = fp.u32()? as usize;
    set_run(fp, map, first, count)
}

fn set_run(fp: &mut Reader<'_>, map: &mut CharToGid, first: u32, count: usize) -> Result<()> {
    let gids = fp.u16s(count)?;
    map.reserve_work(count)?;
    for (i, gid) in gids.enumerate() {
        map.set(first.saturating_add(i as u32), i64::from(gid))?;
    }
    Ok(())
}

fn format_12(fp: &mut Reader<'_>, map: &mut CharToGid) -> Result<()> {
    fp.exact(10)?;
    let ngroups = fp.u32()?;
    for _ in 0..ngroups {
        let (start, end, gid) = (fp.u32()?, fp.u32()?, fp.u32()?);
        if end < start {
            continue;
        }
        map.reserve_work((end - start) as usize + 1)?;
        for (i, char) in (start..=end).enumerate() {
            map.set(char, i64::from(gid) + i as i64)?;
        }
    }
    Ok(())
}
