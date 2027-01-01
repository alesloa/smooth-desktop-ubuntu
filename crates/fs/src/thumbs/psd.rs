//! The finished picture that Photoshop keeps at the end of a .psd or .psb. It is made small while it is read, so that a huge
//! file takes no more memory than a small one.
use super::pic::Pic;
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

fn bad() -> io::Error {
    io::ErrorKind::InvalidData.into()
}
fn num<const N: usize>(r: &mut impl Read) -> io::Result<u64> {
    let mut b = [0u8; N];
    r.read_exact(&mut b)?;
    Ok(b.iter().fold(0, |a, &x| a << 8 | x as u64))
}
struct Head {
    big: bool,
    planes: usize,
    w: usize,
    h: usize,
    depth: usize,
    mode: u64,
}
fn head(r: &mut impl Read) -> io::Result<Head> {
    if num::<4>(r)? != 0x3842_5053 {
        return Err(bad());
    }
    let version = num::<2>(r)?;
    num::<6>(r)?;
    let (planes, h, w) = (num::<2>(r)? as usize, num::<4>(r)? as usize, num::<4>(r)? as usize);
    let (depth, mode) = (num::<2>(r)? as usize, num::<2>(r)?);
    if !matches!(version, 1 | 2) || w == 0 || h == 0 || w > 300_000 || h > 300_000 || planes == 0 || planes > 56 {
        return Err(bad());
    }
    Ok(Head { big: version == 2, planes, w, h, depth, mode })
}
pub fn size(p: &Path) -> Option<(u32, u32)> {
    head(&mut File::open(p).ok()?).ok().map(|h| (h.w as u32, h.h as u32))
}

/// Undoes PackBits. What is missing stays as it was.
fn unpack(mut src: &[u8], out: &mut [u8]) {
    let mut at = 0;
    while let (Some((&n, rest)), true) = (src.split_first(), at < out.len()) {
        src = rest;
        if n < 128 {
            let k = (n as usize + 1).min(src.len());
            let fits = k.min(out.len() - at);
            out[at..at + fits].copy_from_slice(&src[..fits]);
            (src, at) = (&src[k..], at + fits);
        } else if n > 128 {
            let Some((&v, rest)) = src.split_first() else { return };
            let fits = (257 - n as usize).min(out.len() - at);
            out[at..at + fits].fill(v);
            (src, at) = (rest, at + fits);
        }
    }
}

/// At most `most` on a side. `go`: false, nobody waits for it any more.
pub fn read(p: &Path, most: u32, go: &dyn Fn() -> bool) -> Option<Pic> {
    decode(&mut BufReader::with_capacity(1 << 16, File::open(p).ok()?), most as usize, go).ok()
}

fn decode(r: &mut (impl Read + Seek), most: usize, go: &dyn Fn() -> bool) -> io::Result<Pic> {
    let Head { big, planes, w, h, depth, mode } = head(r)?;
    let inks = match mode {
        1 | 8 => 1,
        3 => 3,
        4 => 4,
        _ => return Err(bad()),
    };
    if !matches!(depth, 8 | 16) || planes < inks {
        return Err(bad());
    }
    for _ in 0..2 {
        let n = num::<4>(r)?;
        r.seek(SeekFrom::Current(n as i64))?;
    }
    let layers = if big { num::<8>(r)? } else { num::<4>(r)? };
    let after = r.stream_position()?.checked_add(layers).ok_or_else(bad)?;
    // A negative number of layers says that the first plane after the colours is how much of the picture is there.
    let mut clear = false;
    if layers > 10 {
        let info = if big { num::<8>(r)? } else { num::<4>(r)? };
        clear = info > 0 && num::<2>(r)? as u16 as i16 <= 0;
    }
    r.seek(SeekFrom::Start(after))?;
    let used = if clear && planes > inks && mode != 4 { inks + 1 } else { inks };
    let packed = match num::<2>(r)? {
        0 => false,
        1 => true,
        _ => return Err(bad()),
    };
    let long = w * depth / 8;
    let mut lengths: Vec<u32> = vec![];
    if packed {
        for _ in 0..planes * h {
            lengths.push(if big { num::<4>(r)? } else { num::<2>(r)? } as u32);
        }
    }
    let scale = (most as f64 / w.max(h) as f64).min(1.0);
    let (tw, th) = (((w as f64 * scale) as usize).max(1), ((h as f64 * scale) as usize).max(1));
    let columns: Vec<usize> = (0..w).map(|x| x * tw / w).collect();
    let mut wide = vec![0u32; tw];
    for &c in &columns {
        wide[c] += 1;
    }
    let mut out = vec![vec![0u8; tw * th]; used];
    let (mut src, mut row, mut sum) = (vec![], vec![0u8; long], vec![0u64; tw]);
    for (c, plane) in out.iter_mut().enumerate() {
        let mut rows = 0;
        for y in 0..h {
            if y % 64 == 0 && !go() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            if packed {
                // No row packs into more than twice its length.
                let n = lengths[c * h + y] as usize;
                if n > long * 2 + 16 {
                    return Err(bad());
                }
                src.resize(n, 0);
                r.read_exact(&mut src)?;
                unpack(&src, &mut row);
            } else {
                r.read_exact(&mut row)?;
            }
            for (x, v) in row.iter().step_by(depth / 8).enumerate() {
                sum[columns[x]] += *v as u64;
            }
            rows += 1;
            let to = y * th / h;
            if y + 1 == h || (y + 1) * th / h != to {
                for x in 0..tw {
                    plane[to * tw + x] = (sum[x] / (wide[x] as u64 * rows)) as u8;
                }
                sum.fill(0);
                rows = 0;
            }
        }
    }
    let mut px = Vec::with_capacity(tw * th * 4);
    #[allow(clippy::needless_range_loop)] // The same dot of each colour.
    for i in 0..tw * th {
        let v = |c: usize| out[c][i] as u32;
        let (mut rgb, a) = match mode {
            // Inks are kept the other way round: 255 is none.
            4 => ([v(0) * v(3) / 255, v(1) * v(3) / 255, v(2) * v(3) / 255], 255),
            3 => ([v(0), v(1), v(2)], if used > 3 { v(3) } else { 255 }),
            _ => ([v(0); 3], if used > 1 { v(1) } else { 255 }),
        };
        // It is kept as seen on white paper.
        if a < 255 {
            for c in &mut rgb {
                *c = (*c + a).saturating_sub(255).min(a);
            }
        }
        px.extend([rgb[0] as u8, rgb[1] as u8, rgb[2] as u8, a as u8]);
    }
    Ok(Pic { w: tw as u32, h: th as u32, px })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(planes: u16, w: u32, h: u32, layers: i16, data: &[u8]) -> Vec<u8> {
        let mut v = b"8BPS\0\x01\0\0\0\0\0\0".to_vec();
        v.extend(planes.to_be_bytes());
        for n in [h, w] {
            v.extend(n.to_be_bytes());
        }
        v.extend([0, 8, 0, 3]);
        v.extend([0; 8]);
        v.extend(12u32.to_be_bytes());
        v.extend(8u32.to_be_bytes());
        v.extend(layers.to_be_bytes());
        v.extend([0; 6]);
        v.extend(data);
        v
    }
    #[test]
    fn plain_and_packed_pictures() {
        // 2 x 1: red, blue
        let raw = file(3, 2, 1, 1, &[0, 0, 255, 0, 0, 0, 0, 255]);
        let p = decode(&mut io::Cursor::new(raw), 100, &|| true).unwrap();
        assert_eq!((p.w, p.h, p.px), (2, 1, vec![255, 0, 0, 255, 0, 0, 255, 255]));
        // 4 x 1, every plane one run, half there
        let packed = file(4, 4, 1, -1, &[0, 1, 0, 2, 0, 2, 0, 2, 0, 2, 253, 255, 253, 127, 253, 127, 253, 128]);
        let p = decode(&mut io::Cursor::new(packed), 2, &|| true).unwrap();
        assert_eq!((p.w, p.h, p.px), (2, 1, [128, 0, 0, 128].repeat(2)));
        assert!(decode(&mut io::Cursor::new(b"8BPS\0\x01".to_vec()), 2, &|| true).is_err());
    }
}
