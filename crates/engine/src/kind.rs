#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    Folder,
    Picture,
    Video,
    Music,
    Code,
    Document,
    Archive,
    Other,
}

impl Kind {
    const ALL: [Kind; 8] = [
        Kind::Folder,
        Kind::Picture,
        Kind::Video,
        Kind::Music,
        Kind::Code,
        Kind::Document,
        Kind::Archive,
        Kind::Other,
    ];

    /// The kind that `kind as u8` came from.
    pub(crate) fn from_number(number: u8) -> Option<Kind> {
        Kind::ALL.get(usize::from(number)).copied()
    }

    /// Takes the lowercase name of a file.
    pub(crate) fn of_file(folded: &[u8]) -> Kind {
        let Some(dot) = memchr::memrchr(b'.', folded) else {
            return Kind::Other;
        };
        match &folded[dot + 1..] {
            b"png" | b"jpg" | b"jpeg" | b"gif" | b"webp" | b"svg" | b"bmp" | b"ico" | b"avif"
            | b"heic" | b"tif" | b"tiff" | b"psd" | b"raw" | b"cr2" | b"nef" | b"dng" => {
                Kind::Picture
            }
            b"mp4" | b"mov" | b"mkv" | b"webm" | b"avi" | b"wmv" | b"m4v" => Kind::Video,
            b"mp3" | b"flac" | b"wav" | b"m4a" | b"ogg" | b"opus" | b"aac" | b"wma" | b"aiff" => {
                Kind::Music
            }
            b"zip" | b"rar" | b"7z" | b"tar" | b"gz" | b"tgz" | b"xz" | b"bz2" | b"zst"
            | b"iso" | b"cab" => Kind::Archive,
            b"rs" | b"ts" | b"tsx" | b"js" | b"jsx" | b"mjs" | b"cjs" | b"py" | b"go" | b"c"
            | b"h" | b"cpp" | b"hpp" | b"cs" | b"java" | b"kt" | b"swift" | b"rb" | b"php"
            | b"lua" | b"sh" | b"ps1" | b"bat" | b"sql" | b"html" | b"css" | b"scss" | b"vue"
            | b"svelte" | b"astro" | b"json" | b"toml" | b"yaml" | b"yml" | b"xml" => Kind::Code,
            b"pdf" | b"doc" | b"docx" | b"xls" | b"xlsx" | b"csv" | b"ppt" | b"pptx" | b"txt"
            | b"md" | b"rtf" | b"odt" | b"ods" | b"odp" | b"epub" | b"pages" => Kind::Document,
            _ => Kind::Other,
        }
    }
}
