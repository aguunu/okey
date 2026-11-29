//! Binary save/load of solver tables (the "opening book" from the full solve).
//!
//! Layout (little endian):
//! `b"OKEYBOOK"`, u32 version, u8 cell tag, u32 k, u32 universe mask,
//! u32 root_mean length + f32 values, u32 layer count, then per layer:
//! u8 kind (4 or 2), u32 m, u64 cell count, raw cells.

use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::Path;

use super::mode::{Cell, Q16};
use super::solver::{Layout, Tables};
use super::universe::Universe;

const MAGIC: &[u8; 8] = b"OKEYBOOK";
const VERSION: u32 = 1;
const CHUNK: usize = 1 << 20;

pub type Book = Tables<Q16>;

fn write_u32(w: &mut impl Write, v: u32) -> io::Result<()> {
    w.write_all(&v.to_le_bytes())
}

fn read_u32(r: &mut impl Read) -> io::Result<u32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}

fn invalid(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_string())
}

pub fn save(book: &Book, path: &Path) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut w = BufWriter::new(File::create(path)?);
    w.write_all(MAGIC)?;
    write_u32(&mut w, VERSION)?;
    w.write_all(&[Q16::TAG])?;
    write_u32(&mut w, book.k as u32)?;
    write_u32(&mut w, book.universe.mask)?;
    let root = book.root_mean.clone().unwrap_or_default();
    write_u32(&mut w, root.len() as u32)?;
    for v in &root {
        w.write_all(&v.to_le_bytes())?;
    }

    let layers: Vec<(u8, u32, &Vec<Q16>)> = book
        .c4
        .iter()
        .enumerate()
        .filter_map(|(m, t)| t.as_ref().map(|t| (4u8, m as u32, t)))
        .chain(book.c2.iter().enumerate().filter_map(|(m, t)| t.as_ref().map(|t| (2u8, m as u32, t))))
        .collect();
    write_u32(&mut w, layers.len() as u32)?;
    let mut buf = Vec::with_capacity(CHUNK * 2);
    for (kind, m, cells) in layers {
        w.write_all(&[kind])?;
        write_u32(&mut w, m)?;
        w.write_all(&(cells.len() as u64).to_le_bytes())?;
        for chunk in cells.chunks(CHUNK) {
            buf.clear();
            buf.extend(chunk.iter().flat_map(|c| c.0.to_le_bytes()));
            w.write_all(&buf)?;
        }
    }
    w.flush()
}

pub fn load(path: &Path) -> io::Result<Book> {
    let mut r = BufReader::new(File::open(path)?);
    let mut magic = [0u8; 8];
    r.read_exact(&mut magic)?;
    if &magic != MAGIC {
        return Err(invalid("not an okey book file"));
    }
    if read_u32(&mut r)? != VERSION {
        return Err(invalid("unsupported book version"));
    }
    let mut tag = [0u8; 1];
    r.read_exact(&mut tag)?;
    if tag[0] != Q16::TAG {
        return Err(invalid("unsupported cell type"));
    }
    let k = read_u32(&mut r)? as usize;
    let universe = Universe::new(read_u32(&mut r)?);
    let n = universe.n as usize;
    let root_len = read_u32(&mut r)? as usize;
    let mut root = Vec::with_capacity(root_len);
    for _ in 0..root_len {
        let mut b = [0u8; 4];
        r.read_exact(&mut b)?;
        root.push(f32::from_le_bytes(b));
    }

    let mut c4: Vec<Option<Vec<Q16>>> = (0..=n).map(|_| None).collect();
    let mut c2: Vec<Option<Vec<Q16>>> = (0..=n).map(|_| None).collect();
    let layers = read_u32(&mut r)?;
    let mut buf = vec![0u8; CHUNK * 2];
    for _ in 0..layers {
        let mut kind = [0u8; 1];
        r.read_exact(&mut kind)?;
        let m = read_u32(&mut r)? as usize;
        let mut len = [0u8; 8];
        r.read_exact(&mut len)?;
        let len = u64::from_le_bytes(len) as usize;
        if m > n {
            return Err(invalid("layer out of range"));
        }
        let mut cells = Vec::with_capacity(len);
        while cells.len() < len {
            let take = (len - cells.len()).min(CHUNK);
            r.read_exact(&mut buf[..take * 2])?;
            cells.extend(buf[..take * 2].as_chunks::<2>().0.iter().map(|b| Q16(u16::from_le_bytes(*b))));
        }
        match kind[0] {
            4 => c4[m] = Some(cells),
            2 => c2[m] = Some(cells),
            _ => return Err(invalid("unknown layer kind")),
        }
    }
    Ok(Tables { universe, k, layout: Layout::Dense, c4, c2, root_mean: (!root.is_empty()).then_some(root) })
}
