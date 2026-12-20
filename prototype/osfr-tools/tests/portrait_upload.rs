//! L071: the portrait upload's request parsing, PNG rebuild and storage. Synthetic images only.
use osfr_tools::portrait_upload::{
    self, CONTENT_TYPE, MAX_REQUEST, crc32, parse_request, rebuild_png, request_length,
};

#[path = "common/portrait_png.rs"]
mod portrait_png;
use portrait_png::{png, png_with_rows};

/// The client's request: the fixed boundary, the two fields, then the two files.
fn request(guid: &str, image_type: &str, files: &[(&str, &str, &[u8])]) -> Vec<u8> {
    let mut body = Vec::new();
    for (name, value) in [("imageType", image_type), ("characterId", guid)] {
        body.extend(
            format!("--AaBb432101234bBaA\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n")
                .bytes(),
        );
    }
    for (name, file, data) in files {
        body.extend(format!("--AaBb432101234bBaA\r\nContent-Disposition: form-data; name=\"{name}\"; filename=\"{file}\"\r\nContent-Type: image/png\r\n\r\n").bytes());
        body.extend(*data);
        body.extend(b"\r\n");
    }
    body.extend(b"--AaBb432101234bBaA--\r\n");
    let mut raw = format!(
        "POST /image HTTP/1.1\r\nHost: realm\r\nContent-Type: {CONTENT_TYPE}\r\nContent-Length: {}\r\n\r\n",
        body.len()
    )
    .into_bytes();
    raw.extend(body);
    raw
}

#[test]
fn crc32_matches_the_standard_vector() {
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
}

/// A good image comes back rebuilt (and stable when rebuilt again); ancillary chunks are dropped.
#[test]
fn a_client_png_is_rebuilt_from_its_pixels() {
    for (colour, filter) in [(6, 0), (6, 4), (2, 1), (2, 3)] {
        let text: (&[u8; 4], &[u8]) = (b"tEXt", b"Comment\0hello");
        let original = png((70, 70), colour, filter, &[text]);
        let rebuilt = rebuild_png(&original, (70, 70)).unwrap();
        assert!(
            !rebuilt.windows(4).any(|w| w == b"tEXt"),
            "ancillary chunk dropped"
        );
        assert_eq!(rebuild_png(&rebuilt, (70, 70)).unwrap(), rebuilt);
    }
}

/// Anything other than an exact-size 8-bit RGB/RGBA image with sound chunks and rows is refused.
#[test]
fn malformed_or_unexpected_pngs_are_refused() {
    let good = png((70, 70), 6, 0, &[]);
    let mut bad_crc = good.clone();
    let last = bad_crc.len() - 1;
    bad_crc[last] ^= 1;
    let stride = 1 + 70 * 4;
    let mut bomb = vec![0; stride * 70 * 4];
    for row in bomb.chunks_mut(stride) {
        row[0] = 0;
    }
    let palette: (&[u8; 4], &[u8]) = (b"PLTE", &[0, 0, 0]);
    let unknown: (&[u8; 4], &[u8]) = (b"ZZZZ", b"x");
    for (case, bytes) in [
        ("wrong size", png((70, 71), 6, 0, &[])),
        ("filter 5", png((70, 70), 6, 5, &[])),
        ("palette chunk", png((70, 70), 6, 0, &[palette])),
        ("unknown critical chunk", png((70, 70), 6, 0, &[unknown])),
        ("bad chunk checksum", bad_crc),
        ("too many rows", png_with_rows((70, 70), 6, &[], &bomb)),
        (
            "too few rows",
            png_with_rows((70, 70), 6, &[], &bomb[..stride * 69]),
        ),
        ("not a png", b"GIF89a".to_vec()),
        ("truncated", good[..good.len() - 12].to_vec()),
    ] {
        assert!(rebuild_png(&bytes, (70, 70)).is_err(), "{case}");
    }
    // Grey (0) and other colour types are outside what the client's Fotomat writes (R).
    assert!(rebuild_png(&png((70, 70), 0, 0, &[]), (70, 70)).is_err());
}

/// The client's request parses whole; the portrait's CRC is of the bytes the client sent (its 115
/// carries that), and the stored images are the rebuilt ones.
#[test]
fn the_client_request_parses_and_stores_by_guid() {
    let portrait = png((180, 330), 6, 0, &[]);
    let headshot = png((70, 70), 2, 0, &[]);
    let raw = request(
        "4242",
        "portrait",
        &[
            ("imageFile", "portrait.png", &portrait),
            ("thumbnailFile", "headshot.png", &headshot),
        ],
    );
    let head_end = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    assert_eq!(
        request_length(&raw[..head_end]),
        Ok(None),
        "headers still arriving"
    );
    assert_eq!(request_length(&raw), Ok(Some(raw.len())));
    let upload = parse_request(&raw).unwrap();
    assert_eq!(upload.character_guid, 4242);
    let (stored, crc) = upload.portrait.clone().unwrap();
    assert_eq!(crc, crc32(&portrait));
    assert_eq!(stored, rebuild_png(&portrait, (180, 330)).unwrap());

    let root = std::env::temp_dir().join(format!("osfr-portraits-{}", std::process::id()));
    portrait_upload::store(&root, &upload).unwrap();
    assert_eq!(portrait_upload::image(&root, 4242, "Portrait"), stored);
    assert_eq!(
        portrait_upload::image(&root, 4242, "Headshot"),
        upload.headshot.unwrap()
    );
    assert!(portrait_upload::image(&root, 4242, "../4242").is_empty());
    assert!(portrait_upload::image(&root, 9, "Portrait").is_empty());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn portrait_refresh_invalidates_only_its_own_thumbnail_and_recovers_after_interruption() {
    let root = std::env::temp_dir().join(format!("osfr-portrait-refresh-{}", std::process::id()));
    let first = png((180, 330), 6, 0, &[]);
    let next = png((180, 330), 2, 1, &[]);
    let headshot = png((70, 70), 2, 0, &[]);
    for guid in ["10", "11"] {
        let upload = parse_request(&request(
            guid,
            "portrait",
            &[
                ("imageFile", "portrait.png", &first),
                ("thumbnailFile", "headshot.png", &headshot),
            ],
        ))
        .unwrap();
        portrait_upload::store(&root, &upload).unwrap();
    }
    let refresh = parse_request(&request("10", "portrait", &[("imageFile", "portrait.png", &next)]))
        .unwrap();
    let crc = root.join("10/portrait.crc");
    std::fs::remove_file(&crc).unwrap();
    std::fs::create_dir(&crc).unwrap();
    assert!(portrait_upload::store(&root, &refresh).is_err());
    assert!(portrait_upload::image(&root, 10, "Portrait").is_empty());
    assert!(portrait_upload::image(&root, 10, "Headshot").is_empty());
    std::fs::remove_dir(&crc).unwrap();
    portrait_upload::store(&root, &refresh).unwrap();
    assert_eq!(portrait_upload::image(&root, 10, "Portrait"), next);
    assert!(portrait_upload::image(&root, 10, "Headshot").is_empty());
    assert_eq!(portrait_upload::image(&root, 11, "Portrait"), first);
    assert_eq!(portrait_upload::image(&root, 11, "Headshot"), headshot);

    let path = root.join("11/headshot.png");
    std::fs::write(&path, &first).unwrap();
    assert!(portrait_upload::image(&root, 11, "Headshot").is_empty());
    std::fs::File::create(&path)
        .unwrap()
        .set_len(MAX_REQUEST as u64 + 1)
        .unwrap();
    assert!(portrait_upload::image(&root, 11, "Headshot").is_empty());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn ambiguous_portrait_identity_and_off_route_posts_are_refused() {
    let portrait = png((180, 330), 6, 0, &[]);
    let file: &[(&str, &str, &[u8])] = &[("imageFile", "portrait.png", &portrait)];
    for (name, value) in [("characterId", "11"), ("imageType", "portrait")] {
        let duplicate = format!(
            "10\r\n--AaBb432101234bBaA\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}"
        );
        assert!(parse_request(&request(&duplicate, "portrait", file)).is_err());
    }
    let mut wrong_path = request("10", "portrait", file);
    wrong_path[6..11].copy_from_slice(b"other");
    assert!(parse_request(&wrong_path).is_err());
}

/// Every other shape is refused before anything is stored.
#[test]
fn requests_that_are_not_the_clients_upload_are_refused() {
    let portrait = png((180, 330), 6, 0, &[]);
    let file: &[(&str, &str, &[u8])] = &[("imageFile", "portrait.png", &portrait)];
    let good = request("4242", "portrait", file);
    assert!(parse_request(&good).is_ok());
    let replace = |from: &str, to: &str| {
        let text = String::from_utf8_lossy(&good).replacen(from, to, 1);
        // Keep Content-Length honest so only the change itself is judged.
        let (head, body) = text.split_once("\r\n\r\n").unwrap();
        let head = head
            .lines()
            .map(|line| {
                if line.starts_with("Content-Length") {
                    format!("Content-Length: {}", body.len())
                } else {
                    line.to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join("\r\n");
        format!("{head}\r\n\r\n{body}").into_bytes()
    };
    for (case, raw) in [
        ("GET", replace("POST /image", "GET /image")),
        (
            "other boundary",
            replace("boundary=AaBb432101234bBaA", "boundary=x"),
        ),
        (
            "other image type",
            replace("\r\n\r\nportrait\r\n", "\r\n\r\nbanner\r\n"),
        ),
        ("character 0", request("0", "portrait", file)),
        ("no character", request("abc", "portrait", file)),
        (
            "other file name",
            replace("portrait.png", "../../portrait.png"),
        ),
        (
            "other part name",
            replace("name=\"imageFile\"", "name=\"evil\""),
        ),
        (
            "not image/png",
            replace("Content-Type: image/png", "Content-Type: text/html"),
        ),
        ("no image", request("4242", "portrait", &[])),
        ("no closing boundary", replace("--AaBb432101234bBaA--", "")),
    ] {
        assert!(parse_request(&raw).is_err(), "{case}");
    }
    let mut short = good.clone();
    short.pop();
    assert!(parse_request(&short).is_err(), "length mismatch");
    let huge = format!("POST /image HTTP/1.1\r\nContent-Length: {MAX_REQUEST}\r\n\r\n");
    assert!(
        request_length(huge.as_bytes()).is_err(),
        "over the size cap"
    );
    assert!(
        request_length(b"POST /image HTTP/1.1\r\n\r\n").is_err(),
        "no length"
    );
}
