//! Shared option decoding and metadata for the two language bindings.
//! Payloads travel through readers and writers separately from their metadata.

use crate::{Archive, Error, Format, Limits, OpenOptions, Result, TextEncoding};
use serde::Deserialize;

/// Decode one option or metadata record at the language boundary.
pub fn decode<T: serde::de::DeserializeOwned>(text: &str) -> Result<T> {
    serde_json::from_str(text).map_err(|err| Error::new("ERR_INVALID_ARG_VALUE", err.to_string()))
}
/// Encode a metadata record.
pub fn encode<T: serde::Serialize>(value: &T) -> Result<String> {
    serde_json::to_string(value).map_err(Error::invalid)
}
#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Options {
    format: Option<Format>,
    limits: Limits,
    tar_encoding: Option<String>,
    zip_encoding: Option<String>,
    zip_comment_encoding: Option<String>,
    dos_timezone: Option<String>,
    zip_timestamp: Option<String>,
    zip_separators: Option<String>,
}
fn variant(value: Option<&str>, default: &str, other: &str) -> Result<bool> {
    match value.unwrap_or(default) {
        v if v == default => Ok(false),
        v if v == other => Ok(true),
        v => Err(Error::new(
            "ERR_INVALID_ARG_VALUE",
            format!("invalid option {v:?}"),
        )),
    }
}
/// Decode the common indexed and sequential reader options.
pub fn open_options(text: &str) -> Result<OpenOptions> {
    let args: Options = decode(text)?;
    Ok(OpenOptions {
        format: args.format,
        limits: args.limits,
        tar_encoding: TextEncoding::for_label(args.tar_encoding.as_deref().unwrap_or("utf-8"))?,
        zip_encoding: TextEncoding::for_label(args.zip_encoding.as_deref().unwrap_or("cp437"))?,
        zip_comment_encoding: args
            .zip_comment_encoding
            .as_deref()
            .map(TextEncoding::for_label)
            .transpose()?,
        local_time: variant(args.dos_timezone.as_deref(), "utc", "local")?,
        dos_timestamp: variant(args.zip_timestamp.as_deref(), "auto", "dos")?,
        windows_separators: variant(args.zip_separators.as_deref(), "strict", "windows")?,
    })
}
/// Return the archive-level metadata, without copying the member list.
pub fn archive_info(archive: &Archive) -> Result<String> {
    encode(&(
        &archive.format,
        archive.entries.len(),
        &archive.comment,
        &archive.raw_comment,
    ))
}

pub(crate) fn string_size<S: serde::Serializer>(
    n: &u64,
    s: S,
) -> std::result::Result<S::Ok, S::Error> {
    s.collect_str(n)
}
pub(crate) fn read_size<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<u64, D::Error> {
    String::deserialize(d)?
        .parse()
        .map_err(serde::de::Error::custom)
}
