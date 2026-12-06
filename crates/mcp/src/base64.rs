const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub(crate) fn encode(bytes: &[u8]) -> String {
    let mut output = Vec::with_capacity(bytes.len().div_ceil(3) * 4);
    let quartet = |[a, b, c]: [u8; 3]| {
        [
            DIGITS[(a >> 2) as usize],
            DIGITS[((a & 3) << 4 | b >> 4) as usize],
            DIGITS[((b & 15) << 2 | c >> 6) as usize],
            DIGITS[(c & 63) as usize],
        ]
    };
    let (triples, tail) = bytes.as_chunks::<3>();
    for &triple in triples {
        output.extend_from_slice(&quartet(triple));
    }
    if !tail.is_empty() {
        let mut triple = [0; 3];
        triple[..tail.len()].copy_from_slice(tail);
        let mut last = quartet(triple);
        last[tail.len() + 1..].fill(b'=');
        output.extend_from_slice(&last);
    }
    String::from_utf8(output).expect("base64 alphabet is ASCII")
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn standard_alphabet_and_padding() {
        for (bytes, expected) in [
            (b"".as_slice(), ""),
            (b"f", "Zg=="),
            (b"fo", "Zm8="),
            (b"foo", "Zm9v"),
            (&[251, 255, 255], "+///"),
        ] {
            assert_eq!(encode(bytes), expected);
        }
    }
}
