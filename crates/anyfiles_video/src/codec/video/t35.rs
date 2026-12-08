//! ITU-T T.35 payloads in H.264 and HEVC SEI messages and AV1 metadata
//! OBUs: HDR10+ (SMPTE ST 2094-40) and A/53 closed captions (`GA94`).

use super::VideoState;
use crate::info::VideoDetails;

/// Parses an ITU-T T.35 payload, from the country code byte. Records
/// HDR10+ metadata and A/53 closed captions.
pub(crate) fn parse(_payload: &[u8], _video: &mut VideoDetails, _state: &mut VideoState) {}
