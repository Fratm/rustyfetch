//! Counting installed RPMs straight from rpm's SQLite database.
//!
//! `rpm -qa` has to parse every package header, which is slow. We only need
//! the number of rows in the Packages table, so this walks that one b-tree
//! read-only. File format: https://www.sqlite.org/fileformat2.html

use std::collections::HashMap;
use std::fs::File;
use std::os::unix::fs::FileExt;

const PATHS: &[&str] = &[
    "/usr/lib/sysimage/rpm/rpmdb.sqlite",
    "/var/lib/rpm/rpmdb.sqlite",
];

pub fn count() -> Option<usize> {
    PATHS.iter().find_map(|p| Db::open(p)?.count_rows("Packages"))
}

struct Db {
    file: File,
    page_size: usize,
    wal: Option<File>,
    /// Page number -> offset in the WAL of its newest committed copy.
    wal_pages: HashMap<u32, u64>,
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn be16(b: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?) as usize)
}

fn varint(b: &[u8], at: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    for i in 0..9 {
        let byte = *b.get(*at)?;
        *at += 1;
        if i == 8 {
            return Some(v << 8 | byte as u64);
        }
        v = v << 7 | (byte & 0x7f) as u64;
        if byte & 0x80 == 0 {
            break;
        }
    }
    Some(v)
}

impl Db {
    fn open(path: &str) -> Option<Db> {
        let file = File::open(path).ok()?;
        let mut header = [0u8; 100];
        file.read_exact_at(&mut header, 0).ok()?;
        if &header[..16] != b"SQLite format 3\0" {
            return None;
        }
        let page_size = match be16(&header, 16)? {
            1 => 65536,
            n if n >= 512 && n.is_power_of_two() => n,
            _ => return None,
        };
        let mut db = Db { file, page_size, wal: None, wal_pages: HashMap::new() };
        if let Ok(wal) = File::open(format!("{path}-wal")) {
            db.index_wal(&wal);
            db.wal = Some(wal);
        }
        Some(db)
    }

    /// Recent changes can still be in the write-ahead log. Note which pages it
    /// overrides, honoring only frames that belong to a committed transaction.
    fn index_wal(&mut self, wal: &File) {
        let mut header = [0u8; 32];
        if wal.read_exact_at(&mut header, 0).is_err()
            || be32(&header, 0).map(|m| m & !1) != Some(0x377f_0682)
            || be32(&header, 8) != Some(self.page_size as u32)
        {
            return;
        }
        let mut pending = Vec::new();
        let mut at = 32u64;
        let mut frame = [0u8; 24];
        while wal.read_exact_at(&mut frame, at).is_ok() && frame[8..16] == header[16..24] {
            let page = u32::from_be_bytes(frame[..4].try_into().unwrap());
            pending.push((page, at + 24));
            if frame[4..8] != [0; 4] {
                self.wal_pages.extend(pending.drain(..));
            }
            at += 24 + self.page_size as u64;
        }
    }

    fn page(&self, number: u32) -> Option<Vec<u8>> {
        let mut buf = vec![0; self.page_size];
        match (self.wal_pages.get(&number), &self.wal) {
            (Some(at), Some(wal)) => wal.read_exact_at(&mut buf, *at).ok()?,
            _ => {
                let at = (number as u64).checked_sub(1)? * self.page_size as u64;
                self.file.read_exact_at(&mut buf, at).ok()?
            }
        }
        Some(buf)
    }

    /// Call `leaf(page, header offset, cell count)` for every leaf of a table.
    fn walk(&self, root: u32, leaf: &mut dyn FnMut(&[u8], usize, usize)) -> Option<()> {
        let mut stack = vec![root];
        let mut visited = 0;
        while let Some(number) = stack.pop() {
            visited += 1;
            if visited > 1_000_000 {
                return None; // a loop: the file is damaged or changing under us
            }
            let page = self.page(number)?;
            let at = if number == 1 { 100 } else { 0 };
            let cells = be16(&page, at + 3)?;
            match page[at] {
                0x0d => leaf(&page, at, cells),
                0x05 => {
                    stack.push(be32(&page, at + 8)?);
                    for i in 0..cells {
                        let cell = be16(&page, at + 12 + 2 * i)?;
                        stack.push(be32(&page, cell)?);
                    }
                }
                _ => return None,
            }
        }
        Some(())
    }

    fn count_rows(&self, table: &str) -> Option<usize> {
        let mut root = None;
        self.walk(1, &mut |page, at, cells| {
            for i in 0..cells {
                if let Some((name, page_no)) = schema_entry(page, at + 8 + 2 * i) {
                    if name == table.as_bytes() {
                        root = Some(page_no);
                    }
                }
            }
        })?;
        let mut rows = 0;
        self.walk(root?, &mut |_, _, cells| rows += cells)?;
        Some(rows)
    }
}

/// Decode a sqlite_schema row (type, name, tbl_name, rootpage, sql) for a
/// table, returning its name and root page.
fn schema_entry(page: &[u8], pointer: usize) -> Option<(&[u8], u32)> {
    let mut at = be16(page, pointer)?;
    varint(page, &mut at)?; // payload size
    varint(page, &mut at)?; // rowid
    let start = at;
    let header_len = varint(page, &mut at)? as usize;
    let mut types = [0u64; 4];
    for t in &mut types {
        *t = varint(page, &mut at)?;
    }
    let mut body = start.checked_add(header_len)?;
    let mut text = |t: u64| {
        let len = usize::try_from(t.checked_sub(13)? / 2).ok()?;
        let s = page.get(body..body.checked_add(len)?)?;
        body += len;
        Some(s)
    };
    let kind = text(types[0])?;
    let name = text(types[1])?;
    text(types[2])?;
    if kind != b"table" {
        return None;
    }
    let size = match types[3] {
        n @ 1..=4 => n as usize,
        9 => return Some((name, 1)),
        _ => return None,
    };
    let root = page.get(body..body + size)?.iter().fold(0u32, |v, b| v << 8 | *b as u32);
    Some((name, root))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RUSTYFETCH_TEST_DB=/path/to.sqlite RUSTYFETCH_TEST_ROWS=n cargo test
    #[test]
    fn counts_real_database() {
        let (Ok(path), Ok(rows)) =
            (std::env::var("RUSTYFETCH_TEST_DB"), std::env::var("RUSTYFETCH_TEST_ROWS"))
        else {
            return;
        };
        let got = Db::open(&path).and_then(|d| d.count_rows("Packages"));
        assert_eq!(got, rows.parse().ok());
    }

    #[test]
    fn varints() {
        let mut at = 0;
        assert_eq!(varint(&[0x81, 0x00], &mut at), Some(128));
        assert_eq!(at, 2);
        assert_eq!(varint(&[0xff], &mut 0), None);
    }
}
