#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct FileEntry {
    pub(super) path: String,
    pub(super) is_directory: bool,
}

impl FileEntry {
    pub(super) fn display_path(&self) -> &str {
        match self.path.trim_end_matches('/') {
            "" => "/",
            trimmed => trimmed,
        }
    }
}

pub(super) struct QuickState {
    pub(super) change_count: i64,
    pub(super) has_string: bool,
    pub(super) can_read_image: bool,
}

pub(super) fn unpack_strings(mut bytes: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    while bytes.len() >= 4 {
        let len = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
        bytes = &bytes[4..];
        let Some((chunk, rest)) = bytes.split_at_checked(len) else {
            break;
        };
        if let Ok(text) = std::str::from_utf8(chunk) {
            out.push(text.to_owned());
        }
        bytes = rest;
    }
    out
}

pub(super) fn unpack_files(mut bytes: &[u8]) -> Vec<FileEntry> {
    let mut out = Vec::new();
    while bytes.len() >= 5 {
        let is_directory = bytes[0] != 0;
        let len = u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]) as usize;
        bytes = &bytes[5..];
        let Some((chunk, rest)) = bytes.split_at_checked(len) else {
            break;
        };
        if let Ok(path) = std::str::from_utf8(chunk) {
            out.push(FileEntry { path: path.to_owned(), is_directory });
        }
        bytes = rest;
    }
    out
}

pub(super) fn pack_items(types: &[String], files: &[FileEntry]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(types.len() as u32).to_le_bytes());
    for kind in types {
        let bytes = kind.as_bytes();
        out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(bytes);
    }
    out.extend_from_slice(&(files.len() as u32).to_le_bytes());
    for file in files {
        let path = file.display_path().as_bytes();
        out.push(u8::from(file.is_directory));
        out.extend_from_slice(&(path.len() as u32).to_le_bytes());
        out.extend_from_slice(path);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncated_and_invalid_utf8_streams_stop_cleanly() {
        let mut strings = Vec::new();
        strings.extend_from_slice(&3u32.to_le_bytes());
        strings.extend_from_slice(b"one");
        strings.extend_from_slice(&2u32.to_le_bytes());
        strings.extend_from_slice(&[0xff, 0xfe]);
        strings.extend_from_slice(&3u32.to_le_bytes());
        strings.extend_from_slice(b"two");
        strings.extend_from_slice(&10u32.to_le_bytes());
        strings.extend_from_slice(b"short");
        assert_eq!(unpack_strings(&strings), vec!["one".to_owned(), "two".to_owned()]);
        assert_eq!(unpack_strings(&[1, 2, 3]), Vec::<String>::new());

        let mut files = Vec::new();
        files.push(0);
        files.extend_from_slice(&5u32.to_le_bytes());
        files.extend_from_slice(b"/a/b1");
        files.push(1);
        files.extend_from_slice(&2u32.to_le_bytes());
        files.extend_from_slice(&[0xff, 0x80]);
        files.push(1);
        files.extend_from_slice(&4u32.to_le_bytes());
        files.extend_from_slice(b"/dir");
        files.push(0);
        files.extend_from_slice(&9u32.to_le_bytes());
        files.extend_from_slice(b"/cut");
        assert_eq!(
            unpack_files(&files),
            vec![
                FileEntry { path: "/a/b1".into(), is_directory: false },
                FileEntry { path: "/dir".into(), is_directory: true },
            ]
        );
        assert_eq!(unpack_files(&[0, 1, 2, 3]), Vec::<FileEntry>::new());
    }

    #[test]
    fn display_path_trims_trailing_slashes_except_root() {
        let entry = |path: &str, is_directory| FileEntry { path: path.into(), is_directory };
        assert_eq!(entry("/tmp/folder///", true).display_path(), "/tmp/folder");
        assert_eq!(entry("/tmp/file.txt", false).display_path(), "/tmp/file.txt");
        assert_eq!(entry("/", true).display_path(), "/");
        assert_eq!(entry("///", true).display_path(), "/");
        assert_eq!(entry("", false).display_path(), "/");

        let packed = pack_items(&["public.file-url".into()], &[entry("/tmp/folder///", true), entry("/", true)]);
        let mut expected = Vec::new();
        expected.extend_from_slice(&1u32.to_le_bytes());
        expected.extend_from_slice(&15u32.to_le_bytes());
        expected.extend_from_slice(b"public.file-url");
        expected.extend_from_slice(&2u32.to_le_bytes());
        expected.push(1);
        expected.extend_from_slice(&11u32.to_le_bytes());
        expected.extend_from_slice(b"/tmp/folder");
        expected.push(1);
        expected.extend_from_slice(&1u32.to_le_bytes());
        expected.extend_from_slice(b"/");
        assert_eq!(packed, expected);
    }
}
