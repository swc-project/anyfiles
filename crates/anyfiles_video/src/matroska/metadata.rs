//! The FFmpeg metadata dictionaries of a Matroska file: `av_dict_set`
//! semantics (keys that match without regard to case, a new value replaces
//! the old one and moves to the end), the conversion of the Tags element
//! (`matroska_convert_tag`), and the time formats of the tags.

use super::header::SimpleTag;
use crate::tags::Tags;

/// An `AVDictionary` with the semantics of `av_dict_set` with no flags.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Dict {
    entries: Vec<(String, String)>,
}

impl Dict {
    /// `av_dict_set(key, value, 0)`: removes an entry whose key matches
    /// without regard to ASCII case (the last entry takes its place), then
    /// appends the new entry. A `None` value only removes.
    pub(super) fn set(&mut self, key: &str, value: Option<&str>) {
        if let Some(index) = self
            .entries
            .iter()
            .position(|(k, _)| k.eq_ignore_ascii_case(key))
        {
            self.entries.swap_remove(index);
        }
        if let Some(value) = value {
            self.entries.push((key.to_owned(), value.to_owned()));
        }
    }

    /// The value of the first entry whose key matches without regard to
    /// case.
    pub(super) fn get(&self, key: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_str())
    }

    /// The value of `key`, else of the first `key-<language>` entry, as
    /// mkvmerge writes the statistics tags with a language.
    pub(super) fn get_any_language(&self, key: &str) -> Option<&str> {
        self.get(key).or_else(|| {
            self.entries
                .iter()
                .find(|(k, _)| {
                    k.len() > key.len() + 1
                        && k.as_bytes().get(key.len()) == Some(&b'-')
                        && k.get(..key.len())
                            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(key))
                })
                .map(|(_, v)| v.as_str())
        })
    }

    /// `ff_metadata_conv` with `ff_mkv_metadata_conv`: renames
    /// `LEAD_PERFORMER` to `performer` and `PART_NUMBER` to `track`.
    fn convert(&mut self) {
        let entries = std::mem::take(&mut self.entries);
        for (key, value) in entries {
            let key = if key.eq_ignore_ascii_case("LEAD_PERFORMER") {
                "performer".to_owned()
            } else if key.eq_ignore_ascii_case("PART_NUMBER") {
                "track".to_owned()
            } else {
                key
            };
            self.set(&key, Some(&value));
        }
    }

    /// The number of entries.
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    /// Copies the entries to `tags` in order.
    pub(super) fn into_tags(self) -> Tags {
        let mut tags = Tags::default();
        for (key, value) in self.entries {
            tags.insert(key, value);
        }
        tags
    }
}

/// `matroska_convert_tag`: adds the SimpleTags to `dict`. A tag with a
/// language other than `und` gets the key `NAME-<language>`, and also
/// `NAME` when it is the default. Nested tags get the key `PARENT/NAME`.
pub(super) fn convert_tags(dict: &mut Dict, tags: &[SimpleTag], prefix: Option<&str>) {
    for tag in tags {
        let Some(name) = &tag.name else {
            continue;
        };
        let language = (tag.language != "und").then_some(tag.language.as_str());
        let mut key = match prefix {
            Some(prefix) => format!("{prefix}/{name}"),
            None => name.clone(),
        };
        truncate_key(&mut key);
        if tag.default || language.is_none() {
            dict.set(&key, tag.value.as_deref());
            if !tag.children.is_empty() {
                convert_tags(dict, &tag.children, Some(&key));
            }
        }
        if let Some(language) = language {
            key.push('-');
            key.push_str(language);
            truncate_key(&mut key);
            dict.set(&key, tag.value.as_deref());
            if !tag.children.is_empty() {
                convert_tags(dict, &tag.children, Some(&key));
            }
        }
    }
    dict.convert();
}

/// FFmpeg builds the keys in a 1024-byte buffer.
fn truncate_key(key: &mut String) {
    if key.len() > 1023 {
        let mut end = 1023;
        while !key.is_char_boundary(end) {
            end -= 1;
        }
        key.truncate(end);
    }
}

/// The number of microseconds between 1970-01-01 and 2001-01-01.
const EPOCH_2001_US: i64 = 978_307_200_000_000;

/// The Unix time in microseconds of a `DateUTC` value, as FFmpeg
/// `matroska_metadata_creation_time` computes it.
pub(super) fn date_utc_micros(date_utc: i64) -> i64 {
    (date_utc / 1000).saturating_add(EPOCH_2001_US)
}

/// Formats a Unix time in microseconds as `avpriv_dict_set_timestamp`:
/// `2024-05-06T07:08:09.123000Z`.
pub(super) fn format_timestamp(micros: i64) -> String {
    let seconds = micros.div_euclid(1_000_000);
    let fraction = micros.rem_euclid(1_000_000);
    let days = seconds.div_euclid(86_400);
    let rest = seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{fraction:06}Z",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

/// The proleptic Gregorian date of a day number since 1970-01-01.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// Parses a `DURATION` tag value, `HH:MM:SS.nnnnnnnnn`, to seconds.
pub(super) fn parse_duration(text: &str) -> Option<f64> {
    let mut parts = text.trim().split(':');
    let hours: f64 = parts.next()?.trim().parse::<u64>().ok()? as f64;
    let minutes: f64 = parts.next()?.trim().parse::<u64>().ok()? as f64;
    let seconds: f64 = parts.next()?.trim().parse().ok()?;
    if parts.next().is_some() || !seconds.is_finite() || seconds < 0.0 {
        return None;
    }
    Some(hours * 3600.0 + minutes * 60.0 + seconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(name: &str, value: &str, language: &str, default: bool) -> SimpleTag {
        SimpleTag {
            name: Some(name.to_owned()),
            value: Some(value.to_owned()),
            language: language.to_owned(),
            default,
            children: Vec::new(),
        }
    }

    #[test]
    fn sets_like_av_dict_set() {
        let mut dict = Dict::default();
        dict.set("title", Some("a"));
        dict.set("encoder", Some("Lavf"));
        dict.set("ARTIST", Some("b"));
        // ENCODER replaces encoder; ARTIST takes its place.
        dict.set("ENCODER", Some("Lavf61"));
        let tags = dict.clone().into_tags();
        assert_eq!(
            tags.iter().collect::<Vec<_>>(),
            [("title", "a"), ("ARTIST", "b"), ("ENCODER", "Lavf61")]
        );
        dict.set("artist", None);
        assert_eq!(dict.get("Artist"), None);
        assert_eq!(dict.len(), 2);
    }

    #[test]
    fn converts_tags() {
        let mut dict = Dict::default();
        let mut parent = tag("TITLE", "x", "eng", false);
        parent.children.push(tag("SORT_WITH", "y", "und", false));
        let tags = [
            parent,
            tag("LEAD_PERFORMER", "p", "und", false),
            tag("DURATION", "00:00:01.000000000", "eng", true),
        ];
        convert_tags(&mut dict, &tags, Some("MOVIE"));
        let tags = dict.clone().into_tags();
        assert_eq!(
            tags.iter().collect::<Vec<_>>(),
            [
                ("MOVIE/TITLE-eng", "x"),
                ("MOVIE/TITLE-eng/SORT_WITH", "y"),
                ("MOVIE/LEAD_PERFORMER", "p"),
                ("MOVIE/DURATION", "00:00:01.000000000"),
                ("MOVIE/DURATION-eng", "00:00:01.000000000"),
            ]
        );
        let mut dict = Dict::default();
        convert_tags(&mut dict, &[tag("LEAD_PERFORMER", "p", "und", false)], None);
        assert_eq!(dict.get("performer"), Some("p"));
        let mut dict = Dict::default();
        convert_tags(&mut dict, &[tag("BPS", "1", "eng", false)], None);
        assert_eq!(dict.get_any_language("BPS"), Some("1"));
        assert_eq!(dict.get_any_language("BP"), None);
    }

    #[test]
    fn formats_times() {
        assert_eq!(
            format_timestamp(date_utc_micros(0)),
            "2001-01-01T00:00:00.000000Z"
        );
        // 2024-05-06T07:08:09.123Z.
        assert_eq!(
            format_timestamp(1_714_979_289_123_000),
            "2024-05-06T07:08:09.123000Z"
        );
        assert_eq!(format_timestamp(-1), "1969-12-31T23:59:59.999999Z");
        assert_eq!(parse_duration("00:00:01.008000000"), Some(1.008));
        assert_eq!(parse_duration("01:02:03.5"), Some(3723.5));
        assert_eq!(parse_duration("1.0"), None);
        assert_eq!(parse_duration("a:b:c"), None);
    }
}
