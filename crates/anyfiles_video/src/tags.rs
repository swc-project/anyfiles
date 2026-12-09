//! The metadata dictionary of a container, a stream, or a chapter.

/// An ordered map of metadata keys to values, as the FFmpeg metadata
/// dictionary. When a key repeats, the first value is kept.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tags {
    entries: Vec<(String, String)>,
}

impl Tags {
    /// Adds `value` for `key` when `key` has no value yet. Returns `true`
    /// when the entry was added.
    pub fn insert(&mut self, key: impl Into<String>, value: impl Into<String>) -> bool {
        let key = key.into();
        if self.get(&key).is_some() {
            return false;
        }
        self.entries.push((key, value.into()));
        true
    }

    /// Sets `value` for `key`, and replaces an earlier value.
    pub fn set(&mut self, key: impl Into<String>, value: impl Into<String>) {
        let key = key.into();
        let value = value.into();
        match self.entries.iter_mut().find(|(k, _)| *k == key) {
            Some(entry) => entry.1 = value,
            None => self.entries.push((key, value)),
        }
    }

    /// Returns the value of `key`.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// Removes the value of `key` and returns it.
    pub fn remove(&mut self, key: &str) -> Option<String> {
        let index = self.entries.iter().position(|(k, _)| k == key)?;
        Some(self.entries.remove(index).1)
    }

    /// The number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when there are no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Removes every entry.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// The entries in the order in which they were added.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.entries.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }
}

/// Decodes a tag value: UTF-8, or Latin-1 when the bytes are not valid
/// UTF-8. Trailing NUL bytes are removed.
pub(crate) fn decode_text(bytes: &[u8]) -> String {
    let end = bytes.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
    let bytes = &bytes[..end];
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes.iter().map(|&b| char::from(b)).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_first_value() {
        let mut tags = Tags::default();
        assert!(tags.insert("title", "a"));
        assert!(!tags.insert("title", "b"));
        tags.insert("artist", "c");
        assert_eq!(tags.get("title"), Some("a"));
        assert_eq!(
            tags.iter().collect::<Vec<_>>(),
            [("title", "a"), ("artist", "c")]
        );
        tags.set("title", "d");
        assert_eq!(tags.get("title"), Some("d"));
        assert_eq!(tags.remove("artist").as_deref(), Some("c"));
        assert_eq!(tags.len(), 1);
    }

    #[test]
    fn decodes_latin1() {
        assert_eq!(decode_text(b"caf\xc3\xa9\0\0"), "café");
        assert_eq!(decode_text(b"caf\xe9"), "café");
        assert_eq!(decode_text(b"\0"), "");
    }
}
