/// Lowercases a name and keeps its length in bytes, so an offset in the folded text is also an
/// offset in the name. A letter whose lowercase form has another length stays as it is.
pub fn fold_into(name: &[u8], folded: &mut Vec<u8>) {
    let start = folded.len();
    folded.extend_from_slice(name);
    fold_copy(name, &mut folded[start..]);
}

/// Lowercases `copy`, which holds the same bytes as `name`.
pub fn fold_copy(name: &[u8], copy: &mut [u8]) {
    if name.is_ascii() {
        copy.make_ascii_lowercase();
        return;
    }
    let Ok(text) = std::str::from_utf8(name) else {
        copy.make_ascii_lowercase();
        return;
    };
    for (at, letter) in text.char_indices() {
        let mut lower = letter.to_lowercase();
        let (Some(first), None) = (lower.next(), lower.next()) else {
            continue;
        };
        if first.len_utf8() == letter.len_utf8() {
            first.encode_utf8(&mut copy[at..]);
        }
    }
}

pub fn fold(text: &str) -> Vec<u8> {
    let mut folded = Vec::with_capacity(text.len());
    fold_into(text.as_bytes(), &mut folded);
    folded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lowercases_and_keeps_the_length() {
        for (name, folded) in [
            ("README.md", "readme.md"),
            ("ÉTÉ.TXT", "été.txt"),
            ("İstanbul", "İstanbul"),
            ("ẞ", "ẞ"),
            ("日本.PNG", "日本.png"),
        ] {
            assert_eq!(fold(name), folded.as_bytes(), "{name}");
            assert_eq!(fold(name).len(), name.len());
        }
    }
}
