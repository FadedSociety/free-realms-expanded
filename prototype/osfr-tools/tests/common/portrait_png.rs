use osfr_tools::portrait_upload::crc32;

/// A PNG of `size` with `colour` 2 or 6, every row using `filter`, plus `extra` chunks before
/// IDAT. `rows` overrides the pixel stream (to build broken images).
pub fn png(size: (u32, u32), colour: u8, filter: u8, extra: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let pixel = if colour == 6 { 4 } else { 3 };
    let stride = 1 + size.0 as usize * pixel;
    let mut rows = vec![0x5a; stride * size.1 as usize];
    for row in rows.chunks_mut(stride) {
        row[0] = filter;
    }
    png_with_rows(size, colour, extra, &rows)
}

pub fn png_with_rows(
    size: (u32, u32),
    colour: u8,
    extra: &[(&[u8; 4], &[u8])],
    rows: &[u8],
) -> Vec<u8> {
    let mut out = vec![137, 80, 78, 71, 13, 10, 26, 10];
    let mut ihdr = size.0.to_be_bytes().to_vec();
    ihdr.extend(size.1.to_be_bytes());
    ihdr.extend([8, colour, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    for (kind, data) in extra {
        chunk(&mut out, kind, data);
    }
    chunk(
        &mut out,
        b"IDAT",
        &miniz_oxide::deflate::compress_to_vec_zlib(rows, 6),
    );
    chunk(&mut out, b"IEND", &[]);
    out
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend((data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend(kind);
    out.extend(data);
    let crc = crc32(&out[start..]);
    out.extend(crc.to_be_bytes());
}
