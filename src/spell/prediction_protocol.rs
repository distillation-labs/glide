//! Strict, bounded JSONL framing for the private prediction process boundary.
//!
//! The transport owns only the wire contract. Prompt text is never included in
//! an error value, and no partially validated response is written to stdout.

use std::error::Error as StdError;
use std::fmt;
use std::io::{Read, Write};
use std::str;

use serde::{Deserialize, Serialize};

use super::prediction_types::{
    AdapterIdentity, InputSnapshot, RequestId, Revision, Suggestion, SuggestionKind,
    SuggestionRequest, SuggestionSource, Surface, TextEdit,
};
use super::{PredictionAbstainReason, SuggestionBatch};

const PROTOCOL: &str = "glide.suggestions";
const VERSION: u8 = 1;

const MAX_SNAPSHOT_BYTES: usize = 4 * 1024;
const MAX_REQUEST_BYTES: usize = 8 * 1024;
const MAX_RESPONSE_BYTES: usize = 16 * 1024;
const MAX_CONTEXT_BYTES: usize = 256;
const MAX_CONTEXT_TOKENS: usize = 32;
const MAX_SAFE_GENERATION: u64 = 9_007_199_254_740_991;
const MAX_TOKEN_BYTES: usize = 64;
const MAX_PHRASE_BYTES: usize = 96;
const MAX_PHRASE_TOKENS: usize = 4;
const MAX_MERGED_CANDIDATES: usize = 48;
const MAX_SOURCE_CANDIDATES: usize = 16;

/// A protocol error with a fixed, prompt-free diagnostic.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ProtocolError {
    /// The peer did not send exactly one JSON object followed by LF and EOF.
    InvalidFraming,
    /// A frame exceeded its protocol byte limit.
    FrameTooLarge,
    /// A frame was not valid UTF-8.
    InvalidUtf8,
    /// A frame did not match the strict JSON schema.
    InvalidJson,
    /// A request violated its schema or semantic bounds.
    InvalidRequest,
    /// A prediction batch or response violated the wire contract.
    InvalidResponse,
    /// An input or output operation failed.
    IoFailure,
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::InvalidFraming => "invalid prediction JSONL framing",
            Self::FrameTooLarge => "prediction JSONL frame exceeds its byte limit",
            Self::InvalidUtf8 => "prediction JSONL frame is not UTF-8",
            Self::InvalidJson => "invalid prediction JSON object",
            Self::InvalidRequest => "invalid prediction request",
            Self::InvalidResponse => "invalid prediction response",
            Self::IoFailure => "prediction JSONL I/O failed",
        })
    }
}

impl StdError for ProtocolError {}

/// Reads and handles one complete request, writing one response only on success.
///
/// The caller supplies host identity and provider/profile revisions because
/// those values are deliberately not request fields. `predict` is the sole
/// bridge to the private prediction engine.
pub(super) fn run_jsonl_v1<R, W, F>(
    input: R,
    mut output: W,
    provider_revision: &str,
    profile_revision: Option<u64>,
    adapter: AdapterIdentity,
    surface: Surface,
    predict: F,
) -> Result<(), ProtocolError>
where
    R: Read,
    W: Write,
    F: FnOnce(&SuggestionRequest) -> SuggestionBatch,
{
    let frame = read_frame(input, MAX_REQUEST_BYTES)?;
    let request = decode_request(
        &frame,
        provider_revision,
        profile_revision,
        adapter,
        surface,
    )?;
    let batch = predict(&request.core);
    let response = encode_response(&request, &batch)?;

    output
        .write_all(&response)
        .map_err(|_| ProtocolError::IoFailure)?;
    output.flush().map_err(|_| ProtocolError::IoFailure)
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
struct RequestWire {
    protocol: String,
    version: u8,
    request_id: String,
    generation: u64,
    kind: WireKind,
    snapshot: String,
    cursor_byte: u64,
    anchor_bytes: [u64; 2],
    expected: String,
    context: String,
    configuration_revision: String,
}

#[derive(Clone, Debug)]
struct DecodedRequest {
    wire: RequestWire,
    core: SuggestionRequest,
    provider_revision: String,
    profile_revision: Option<u64>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum WireKind {
    Correction,
    PrefixCompletion,
    NextWord,
    PhraseCompletion,
}

impl WireKind {
    fn from_core(kind: SuggestionKind) -> Self {
        match kind {
            SuggestionKind::Correction => Self::Correction,
            SuggestionKind::PrefixCompletion => Self::PrefixCompletion,
            SuggestionKind::NextWord => Self::NextWord,
            SuggestionKind::PhraseCompletion => Self::PhraseCompletion,
        }
    }

    fn to_core(self) -> SuggestionKind {
        match self {
            Self::Correction => SuggestionKind::Correction,
            Self::PrefixCompletion => SuggestionKind::PrefixCompletion,
            Self::NextWord => SuggestionKind::NextWord,
            Self::PhraseCompletion => SuggestionKind::PhraseCompletion,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
enum WireSource {
    #[serde(rename = "nsspellchecker")]
    NsspellChecker,
    #[serde(rename = "glide_policy")]
    GlidePolicy,
    #[serde(rename = "oasst2_general")]
    Oasst2General,
    #[serde(rename = "oasst2_code")]
    Oasst2Code,
    #[serde(rename = "profile_user")]
    ProfileUser,
}

impl WireSource {
    fn from_core(source: SuggestionSource) -> Self {
        match source {
            SuggestionSource::NsspellChecker => Self::NsspellChecker,
            SuggestionSource::GlidePolicy => Self::GlidePolicy,
            SuggestionSource::Oasst2General => Self::Oasst2General,
            SuggestionSource::Oasst2Code => Self::Oasst2Code,
            SuggestionSource::ProfileUser => Self::ProfileUser,
        }
    }

    fn to_core(self) -> SuggestionSource {
        match self {
            Self::NsspellChecker => SuggestionSource::NsspellChecker,
            Self::GlidePolicy => SuggestionSource::GlidePolicy,
            Self::Oasst2General => SuggestionSource::Oasst2General,
            Self::Oasst2Code => SuggestionSource::Oasst2Code,
            Self::ProfileUser => SuggestionSource::ProfileUser,
        }
    }

    fn index(self) -> usize {
        match self {
            Self::NsspellChecker => 0,
            Self::GlidePolicy => 1,
            Self::Oasst2General => 2,
            Self::Oasst2Code => 3,
            Self::ProfileUser => 4,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum WireAbstainReason {
    NoCandidates,
    LowMargin,
    ProtectedContext,
    UnsupportedInput,
    FeatureNotEnabled,
    BudgetExceeded,
    StaleSnapshot,
    InvalidCandidate,
    ProviderUnavailable,
}

impl From<PredictionAbstainReason> for WireAbstainReason {
    fn from(reason: PredictionAbstainReason) -> Self {
        match reason {
            PredictionAbstainReason::NoCandidates => Self::NoCandidates,
            PredictionAbstainReason::PolicyRejected => Self::LowMargin,
            PredictionAbstainReason::ProtectedContext => Self::ProtectedContext,
            PredictionAbstainReason::UnsupportedInput => Self::UnsupportedInput,
            PredictionAbstainReason::FeatureNotEnabled => Self::FeatureNotEnabled,
            PredictionAbstainReason::StaleRequest => Self::StaleSnapshot,
            PredictionAbstainReason::InvalidCandidate => Self::InvalidCandidate,
            PredictionAbstainReason::ProviderUnavailable => Self::ProviderUnavailable,
        }
    }
}

/// A nullable value whose containing JSON field is still mandatory.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(untagged)]
enum RequiredNullable<T> {
    Null(()),
    Value(T),
}

impl<T> RequiredNullable<T> {
    fn from_option(value: Option<T>) -> Self {
        match value {
            Some(value) => Self::Value(value),
            None => Self::Null(()),
        }
    }

    fn as_option(&self) -> Option<&T> {
        match self {
            Self::Null(()) => None,
            Self::Value(value) => Some(value),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct ResponseWire {
    protocol: String,
    version: u8,
    request_id: String,
    generation: u64,
    kind: WireKind,
    cursor_byte: u64,
    anchor_bytes: [u64; 2],
    configuration_revision: String,
    provider_revision: String,
    profile_revision: RequiredNullable<String>,
    candidates: Vec<CandidateWire>,
    abstain_reason: RequiredNullable<WireAbstainReason>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct CandidateWire {
    ordinal: u8,
    kind: WireKind,
    range_bytes: [u64; 2],
    expected: String,
    replacement: String,
    source: WireSource,
}

fn read_frame<R: Read>(input: R, maximum: usize) -> Result<Vec<u8>, ProtocolError> {
    let limit = u64::try_from(maximum)
        .ok()
        .and_then(|maximum| maximum.checked_add(1))
        .ok_or(ProtocolError::FrameTooLarge)?;
    let mut bytes = Vec::with_capacity(maximum.min(1024));
    input
        .take(limit)
        .read_to_end(&mut bytes)
        .map_err(|_| ProtocolError::IoFailure)?;
    if bytes.len() > maximum {
        return Err(ProtocolError::FrameTooLarge);
    }
    validate_framing(&bytes, maximum)?;
    Ok(bytes)
}

fn validate_framing(bytes: &[u8], maximum: usize) -> Result<&[u8], ProtocolError> {
    if bytes.len() > maximum {
        return Err(ProtocolError::FrameTooLarge);
    }
    if bytes.len() < 2 || bytes.last() != Some(&b'\n') {
        return Err(ProtocolError::InvalidFraming);
    }
    let json = &bytes[..bytes.len() - 1];
    if json.contains(&b'\n') || json.contains(&b'\r') {
        return Err(ProtocolError::InvalidFraming);
    }
    str::from_utf8(json).map_err(|_| ProtocolError::InvalidUtf8)?;
    Ok(json)
}

fn parse_frame<T: for<'de> Deserialize<'de>>(
    bytes: &[u8],
    maximum: usize,
) -> Result<T, ProtocolError> {
    let json = validate_framing(bytes, maximum)?;
    serde_json::from_slice(json).map_err(|_| ProtocolError::InvalidJson)
}

fn decode_request(
    frame: &[u8],
    provider_revision: &str,
    profile_revision: Option<u64>,
    adapter: AdapterIdentity,
    surface: Surface,
) -> Result<DecodedRequest, ProtocolError> {
    let wire: RequestWire = parse_frame(frame, MAX_REQUEST_BYTES)?;
    if wire.protocol != PROTOCOL
        || wire.version != VERSION
        || !valid_request_id(&wire.request_id)
        || wire.generation > MAX_SAFE_GENERATION
        || wire.snapshot.len() > MAX_SNAPSHOT_BYTES
        || wire.snapshot.contains('\0')
        || wire.context.len() > MAX_CONTEXT_BYTES
        || wire.context.contains('\0')
        || wire.context.split_whitespace().count() > MAX_CONTEXT_TOKENS
        || !valid_revision(&wire.configuration_revision)
        || !valid_revision(provider_revision)
    {
        return Err(ProtocolError::InvalidRequest);
    }

    let cursor_byte =
        usize::try_from(wire.cursor_byte).map_err(|_| ProtocolError::InvalidRequest)?;
    let anchor_start =
        usize::try_from(wire.anchor_bytes[0]).map_err(|_| ProtocolError::InvalidRequest)?;
    let anchor_end =
        usize::try_from(wire.anchor_bytes[1]).map_err(|_| ProtocolError::InvalidRequest)?;
    let anchor = anchor_start..anchor_end;
    if wire.snapshot.get(anchor.clone()) != Some(wire.expected.as_str()) {
        return Err(ProtocolError::InvalidRequest);
    }

    let snapshot = InputSnapshot::new(
        wire.snapshot.clone(),
        cursor_byte,
        RequestId::new(wire.request_id.clone()).map_err(|_| ProtocolError::InvalidRequest)?,
        wire.generation,
        profile_revision,
        Revision::new(provider_revision.to_owned()).map_err(|_| ProtocolError::InvalidRequest)?,
        Revision::new(wire.configuration_revision.clone())
            .map_err(|_| ProtocolError::InvalidRequest)?,
        adapter,
        surface,
    )
    .map_err(|_| ProtocolError::InvalidRequest)?;
    let core = SuggestionRequest::new(wire.kind.to_core(), snapshot, anchor, wire.context.clone())
        .map_err(|_| ProtocolError::InvalidRequest)?;

    Ok(DecodedRequest {
        wire,
        core,
        provider_revision: provider_revision.to_owned(),
        profile_revision,
    })
}

fn encode_response(
    request: &DecodedRequest,
    batch: &SuggestionBatch,
) -> Result<Vec<u8>, ProtocolError> {
    if batch.request_id != request.wire.request_id
        || batch.generation != request.wire.generation
        || batch.kind != request.core.kind()
        || batch.candidates.len() > MAX_MERGED_CANDIDATES
    {
        return Err(ProtocolError::InvalidResponse);
    }

    let mut candidates = Vec::with_capacity(batch.candidates.len());
    for (ordinal, suggestion) in batch.candidates.iter().enumerate() {
        let ordinal = u8::try_from(ordinal).map_err(|_| ProtocolError::InvalidResponse)?;
        if suggestion.rank() != ordinal || suggestion.validate_for(&request.core).is_err() {
            return Err(ProtocolError::InvalidResponse);
        }
        let edit = suggestion.edit();
        candidates.push(CandidateWire {
            ordinal,
            kind: WireKind::from_core(suggestion.kind()),
            range_bytes: [
                u64::try_from(edit.range().start).map_err(|_| ProtocolError::InvalidResponse)?,
                u64::try_from(edit.range().end).map_err(|_| ProtocolError::InvalidResponse)?,
            ],
            expected: edit.expected().to_owned(),
            replacement: edit.replacement().to_owned(),
            source: WireSource::from_core(suggestion.source()),
        });
    }

    let response = ResponseWire {
        protocol: PROTOCOL.to_owned(),
        version: VERSION,
        request_id: request.wire.request_id.clone(),
        generation: request.wire.generation,
        kind: request.wire.kind,
        cursor_byte: request.wire.cursor_byte,
        anchor_bytes: request.wire.anchor_bytes,
        configuration_revision: request.wire.configuration_revision.clone(),
        provider_revision: request.provider_revision.clone(),
        profile_revision: RequiredNullable::from_option(
            request
                .profile_revision
                .map(|revision| revision.to_string()),
        ),
        candidates,
        abstain_reason: RequiredNullable::from_option(
            batch.abstain_reason.map(WireAbstainReason::from),
        ),
    };
    validate_response(&response, request)?;

    let mut bytes = serde_json::to_vec(&response).map_err(|_| ProtocolError::InvalidResponse)?;
    bytes.push(b'\n');
    if bytes.len() > MAX_RESPONSE_BYTES {
        return Err(ProtocolError::FrameTooLarge);
    }
    Ok(bytes)
}

#[cfg(test)]
fn decode_response(frame: &[u8], request: &DecodedRequest) -> Result<ResponseWire, ProtocolError> {
    let response: ResponseWire = parse_frame(frame, MAX_RESPONSE_BYTES)?;
    validate_response(&response, request)?;
    Ok(response)
}

fn validate_response(
    response: &ResponseWire,
    request: &DecodedRequest,
) -> Result<(), ProtocolError> {
    if response.protocol != PROTOCOL
        || response.version != VERSION
        || response.request_id != request.wire.request_id
        || response.generation != request.wire.generation
        || response.kind != request.wire.kind
        || response.cursor_byte != request.wire.cursor_byte
        || response.anchor_bytes != request.wire.anchor_bytes
        || response.configuration_revision != request.wire.configuration_revision
        || response.provider_revision != request.provider_revision
        || !valid_revision(&response.provider_revision)
        || response.profile_revision.as_option().map(String::as_str)
            != request
                .profile_revision
                .map(|revision| revision.to_string())
                .as_deref()
        || response
            .profile_revision
            .as_option()
            .is_some_and(|revision| !valid_profile_revision(revision))
        || response.candidates.len() > MAX_MERGED_CANDIDATES
    {
        return Err(ProtocolError::InvalidResponse);
    }

    match (response.candidates.is_empty(), &response.abstain_reason) {
        (true, RequiredNullable::Value(_)) | (false, RequiredNullable::Null(())) => {}
        _ => return Err(ProtocolError::InvalidResponse),
    }

    let mut source_counts = [0usize; 5];
    for (index, candidate) in response.candidates.iter().enumerate() {
        let expected_ordinal = u8::try_from(index).map_err(|_| ProtocolError::InvalidResponse)?;
        if candidate.ordinal != expected_ordinal || candidate.kind != request.wire.kind {
            return Err(ProtocolError::InvalidResponse);
        }
        if !candidate_within_size_limits(candidate) {
            return Err(ProtocolError::InvalidResponse);
        }
        let source_count = &mut source_counts[candidate.source.index()];
        *source_count += 1;
        if *source_count > MAX_SOURCE_CANDIDATES {
            return Err(ProtocolError::InvalidResponse);
        }

        let start = usize::try_from(candidate.range_bytes[0])
            .map_err(|_| ProtocolError::InvalidResponse)?;
        let end = usize::try_from(candidate.range_bytes[1])
            .map_err(|_| ProtocolError::InvalidResponse)?;
        let suggestion = Suggestion::new(
            candidate.kind.to_core(),
            candidate.source.to_core(),
            TextEdit::new(
                start..end,
                candidate.expected.clone(),
                candidate.replacement.clone(),
            ),
            candidate.ordinal,
        );
        if suggestion.validate_for(&request.core).is_err() {
            return Err(ProtocolError::InvalidResponse);
        }
    }
    Ok(())
}

fn candidate_within_size_limits(candidate: &CandidateWire) -> bool {
    match candidate.kind {
        WireKind::Correction | WireKind::PrefixCompletion => {
            candidate.expected.len() <= MAX_TOKEN_BYTES
                && candidate.replacement.len() <= MAX_TOKEN_BYTES
        }
        WireKind::NextWord => {
            candidate.expected.is_empty() && candidate.replacement.len() <= MAX_TOKEN_BYTES
        }
        WireKind::PhraseCompletion => {
            let token_count = candidate.replacement.split_whitespace().count();
            candidate.expected.is_empty()
                && candidate.replacement.len() <= MAX_PHRASE_BYTES
                && (2..=MAX_PHRASE_TOKENS).contains(&token_count)
        }
    }
}

fn valid_request_id(value: &str) -> bool {
    (1..=64).contains(&value.len()) && value.bytes().all(is_revision_byte)
}

fn valid_revision(value: &str) -> bool {
    (1..=128).contains(&value.len()) && value.bytes().all(is_revision_byte)
}

fn is_revision_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-')
}

fn valid_profile_revision(value: &str) -> bool {
    if value == "0" {
        return true;
    }
    if value.is_empty()
        || value.starts_with('0')
        || !value.bytes().all(|byte| byte.is_ascii_digit())
    {
        return false;
    }
    value.parse::<u64>().is_ok()
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::{
        decode_request, decode_response, parse_frame, read_frame, run_jsonl_v1, CandidateWire,
        ProtocolError, RequestWire, RequiredNullable, ResponseWire, WireAbstainReason, WireKind,
        WireSource, MAX_CONTEXT_BYTES, MAX_REQUEST_BYTES, MAX_RESPONSE_BYTES, MAX_SAFE_GENERATION,
        MAX_SNAPSHOT_BYTES,
    };
    use crate::spell::prediction_types::{
        AdapterIdentity, Suggestion, SuggestionKind, SuggestionSource, Surface, TextEdit,
    };
    use crate::spell::{PredictionAbstainReason, SuggestionBatch};

    const CLAUDE_ADAPTER: AdapterIdentity = AdapterIdentity::ClaudeCodeMod;
    const RUNNING_TUI: Surface = Surface::RunningTui;

    fn request_frame(
        kind: &str,
        snapshot: &str,
        cursor: usize,
        start: usize,
        end: usize,
        expected: &str,
        context: &str,
    ) -> Vec<u8> {
        format!(
            "{{\"protocol\":\"glide.suggestions\",\"version\":1,\"request_id\":\"req-1\",\"generation\":7,\"kind\":\"{kind}\",\"snapshot\":{},\"cursor_byte\":{cursor},\"anchor_bytes\":[{start},{end}],\"expected\":{},\"context\":{},\"configuration_revision\":\"config-1\"}}\n",
            serde_json::to_string(snapshot).unwrap(),
            serde_json::to_string(expected).unwrap(),
            serde_json::to_string(context).unwrap(),
        )
        .into_bytes()
    }

    fn decode_valid_request(frame: &[u8]) -> super::DecodedRequest {
        decode_request(frame, "provider-1", None, CLAUDE_ADAPTER, RUNNING_TUI).unwrap()
    }

    fn next_word_frame() -> Vec<u8> {
        request_frame("next_word", "hello ", 6, 6, 6, "", "hello ")
    }

    fn valid_empty_response() -> ResponseWire {
        ResponseWire {
            protocol: "glide.suggestions".to_owned(),
            version: 1,
            request_id: "req-1".to_owned(),
            generation: 7,
            kind: WireKind::NextWord,
            cursor_byte: 6,
            anchor_bytes: [6, 6],
            configuration_revision: "config-1".to_owned(),
            provider_revision: "provider-1".to_owned(),
            profile_revision: RequiredNullable::Null(()),
            candidates: Vec::new(),
            abstain_reason: RequiredNullable::Value(WireAbstainReason::NoCandidates),
        }
    }

    #[test]
    fn request_schema_rejects_duplicate_and_unknown_fields() {
        let duplicate = br#"{"protocol":"glide.suggestions","protocol":"glide.suggestions","version":1,"request_id":"req-1","generation":7,"kind":"next_word","snapshot":"hello ","cursor_byte":6,"anchor_bytes":[6,6],"expected":"","context":"hello ","configuration_revision":"config-1"}
"#;
        assert_eq!(
            parse_frame::<RequestWire>(duplicate, MAX_REQUEST_BYTES),
            Err(ProtocolError::InvalidJson)
        );

        let unknown = br#"{"protocol":"glide.suggestions","version":1,"request_id":"req-1","generation":7,"kind":"next_word","snapshot":"hello ","cursor_byte":6,"anchor_bytes":[6,6],"expected":"","context":"hello ","configuration_revision":"config-1","extra":true}
"#;
        assert_eq!(
            parse_frame::<RequestWire>(unknown, MAX_REQUEST_BYTES),
            Err(ProtocolError::InvalidJson)
        );
    }

    #[test]
    fn response_schema_rejects_duplicate_and_unknown_nested_fields() {
        let duplicate = br#"{"protocol":"glide.suggestions","version":1,"request_id":"req-1","generation":7,"kind":"next_word","cursor_byte":6,"anchor_bytes":[6,6],"configuration_revision":"config-1","provider_revision":"provider-1","profile_revision":null,"candidates":[],"abstain_reason":"no_candidates","abstain_reason":"no_candidates"}
"#;
        assert_eq!(
            parse_frame::<ResponseWire>(duplicate, MAX_RESPONSE_BYTES),
            Err(ProtocolError::InvalidJson)
        );

        let unknown_nested = br#"{"protocol":"glide.suggestions","version":1,"request_id":"req-1","generation":7,"kind":"next_word","cursor_byte":6,"anchor_bytes":[6,6],"configuration_revision":"config-1","provider_revision":"provider-1","profile_revision":null,"candidates":[{"ordinal":0,"kind":"next_word","range_bytes":[6,6],"expected":"","replacement":"world","source":"oasst2_general","extra":1}],"abstain_reason":null}
"#;
        assert_eq!(
            parse_frame::<ResponseWire>(unknown_nested, MAX_RESPONSE_BYTES),
            Err(ProtocolError::InvalidJson)
        );

        let duplicate_nested = br#"{"protocol":"glide.suggestions","version":1,"request_id":"req-1","generation":7,"kind":"next_word","cursor_byte":6,"anchor_bytes":[6,6],"configuration_revision":"config-1","provider_revision":"provider-1","profile_revision":null,"candidates":[{"ordinal":0,"ordinal":0,"kind":"next_word","range_bytes":[6,6],"expected":"","replacement":"world","source":"oasst2_general"}],"abstain_reason":null}
"#;
        assert_eq!(
            parse_frame::<ResponseWire>(duplicate_nested, MAX_RESPONSE_BYTES),
            Err(ProtocolError::InvalidJson)
        );
    }

    #[test]
    fn nullable_response_fields_are_required_even_when_null_is_valid() {
        let missing_profile = br#"{"protocol":"glide.suggestions","version":1,"request_id":"req-1","generation":7,"kind":"next_word","cursor_byte":6,"anchor_bytes":[6,6],"configuration_revision":"config-1","provider_revision":"provider-1","candidates":[],"abstain_reason":"no_candidates"}
"#;
        let missing_abstain = br#"{"protocol":"glide.suggestions","version":1,"request_id":"req-1","generation":7,"kind":"next_word","cursor_byte":6,"anchor_bytes":[6,6],"configuration_revision":"config-1","provider_revision":"provider-1","profile_revision":null,"candidates":[]}
"#;
        assert_eq!(
            parse_frame::<ResponseWire>(missing_profile, MAX_RESPONSE_BYTES),
            Err(ProtocolError::InvalidJson)
        );
        assert_eq!(
            parse_frame::<ResponseWire>(missing_abstain, MAX_RESPONSE_BYTES),
            Err(ProtocolError::InvalidJson)
        );
        assert_eq!(
            valid_empty_response().profile_revision,
            RequiredNullable::Null(())
        );
    }

    #[test]
    fn framing_requires_one_utf8_line_and_eof() {
        assert_eq!(read_frame(Cursor::new(b"{}\n"), 8).unwrap(), b"{}\n");
        for invalid in [
            &b"{}"[..],
            &b"{}\n{}\n"[..],
            &b"{}\ntrailing"[..],
            &b"{}\r\n"[..],
            &b"{\n}\n"[..],
            &[b'{', 0xff, b'}', b'\n'][..],
        ] {
            assert!(read_frame(Cursor::new(invalid), 64).is_err());
        }
        assert_eq!(
            read_frame(Cursor::new(&[b'{', 0xff, b'}', b'\n']), 64),
            Err(ProtocolError::InvalidUtf8)
        );
        assert_eq!(
            read_frame(Cursor::new(b"123456789"), 8),
            Err(ProtocolError::FrameTooLarge)
        );
        assert_eq!(
            parse_frame::<RequestWire>(b"{} {}\n", MAX_REQUEST_BYTES),
            Err(ProtocolError::InvalidJson)
        );
        assert_eq!(
            parse_frame::<ResponseWire>(&vec![b'x'; MAX_RESPONSE_BYTES + 1], MAX_RESPONSE_BYTES),
            Err(ProtocolError::FrameTooLarge)
        );
    }

    #[test]
    fn request_bounds_include_snapshot_context_id_generation_and_frame() {
        let snapshot = "x".repeat(MAX_SNAPSHOT_BYTES + 1);
        let frame = request_frame("next_word", &snapshot, 0, 0, 0, "", "");
        assert_eq!(
            decode_request(&frame, "provider-1", None, CLAUDE_ADAPTER, RUNNING_TUI).unwrap_err(),
            ProtocolError::InvalidRequest
        );

        let context = "x".repeat(MAX_CONTEXT_BYTES + 1);
        let frame = request_frame("next_word", "", 0, 0, 0, "", &context);
        assert_eq!(
            decode_request(&frame, "provider-1", None, CLAUDE_ADAPTER, RUNNING_TUI).unwrap_err(),
            ProtocolError::InvalidRequest
        );

        let too_many_context_tokens =
            request_frame("next_word", "", 0, 0, 0, "", &"word ".repeat(33));
        assert_eq!(
            decode_request(
                &too_many_context_tokens,
                "provider-1",
                None,
                CLAUDE_ADAPTER,
                RUNNING_TUI,
            )
            .unwrap_err(),
            ProtocolError::InvalidRequest
        );

        let unsafe_generation = format!(
            "{{\"protocol\":\"glide.suggestions\",\"version\":1,\"request_id\":\"req-1\",\"generation\":{},\"kind\":\"next_word\",\"snapshot\":\"\",\"cursor_byte\":0,\"anchor_bytes\":[0,0],\"expected\":\"\",\"context\":\"\",\"configuration_revision\":\"config-1\"}}\n",
            MAX_SAFE_GENERATION + 1
        );
        assert_eq!(
            decode_request(
                unsafe_generation.as_bytes(),
                "provider-1",
                None,
                CLAUDE_ADAPTER,
                RUNNING_TUI,
            )
            .unwrap_err(),
            ProtocolError::InvalidRequest
        );

        let bad_id = request_frame("next_word", "", 0, 0, 0, "", "")
            .windows(b"req-1".len())
            .enumerate()
            .find_map(|(index, window)| (window == b"req-1").then_some(index))
            .unwrap();
        let mut frame = request_frame("next_word", "", 0, 0, 0, "", "");
        frame[bad_id..bad_id + 5].copy_from_slice(b"bad x");
        assert_eq!(
            decode_request(&frame, "provider-1", None, CLAUDE_ADAPTER, RUNNING_TUI).unwrap_err(),
            ProtocolError::InvalidRequest
        );
        let oversized_frame = vec![b'a'; MAX_REQUEST_BYTES + 1];
        assert_eq!(
            read_frame(Cursor::new(oversized_frame), MAX_REQUEST_BYTES),
            Err(ProtocolError::FrameTooLarge)
        );
    }

    #[test]
    fn rejects_bad_byte_ranges_and_source_slices() {
        let split_utf8 = request_frame("next_word", "é", 1, 1, 1, "", "");
        assert_eq!(
            decode_request(&split_utf8, "provider-1", None, CLAUDE_ADAPTER, RUNNING_TUI)
                .unwrap_err(),
            ProtocolError::InvalidRequest
        );

        let bad_expected = request_frame("correction", "teh", 3, 0, 3, "the", "");
        assert_eq!(
            decode_request(
                &bad_expected,
                "provider-1",
                None,
                CLAUDE_ADAPTER,
                RUNNING_TUI
            )
            .unwrap_err(),
            ProtocolError::InvalidRequest
        );

        let invalid_anchor_shape = request_frame("next_word", "hello", 2, 2, 2, "", "");
        assert_eq!(
            decode_request(
                &invalid_anchor_shape,
                "provider-1",
                None,
                CLAUDE_ADAPTER,
                RUNNING_TUI,
            )
            .unwrap_err(),
            ProtocolError::InvalidRequest
        );

        let nul_snapshot = request_frame("next_word", "\0", 0, 0, 0, "", "");
        assert_eq!(
            decode_request(
                &nul_snapshot,
                "provider-1",
                None,
                CLAUDE_ADAPTER,
                RUNNING_TUI
            )
            .unwrap_err(),
            ProtocolError::InvalidRequest
        );
        let nul_context = request_frame("next_word", "", 0, 0, 0, "", "\0");
        assert_eq!(
            decode_request(
                &nul_context,
                "provider-1",
                None,
                CLAUDE_ADAPTER,
                RUNNING_TUI
            )
            .unwrap_err(),
            ProtocolError::InvalidRequest
        );

        let private_prompt = "PRIVATE PROMPT CANARY";
        let invalid_prompt = request_frame("next_word", private_prompt, 1, 1, 1, "", "");
        let error = decode_request(
            &invalid_prompt,
            "provider-1",
            None,
            CLAUDE_ADAPTER,
            RUNNING_TUI,
        )
        .unwrap_err();
        assert!(!error.to_string().contains(private_prompt));
    }

    #[test]
    fn response_validation_checks_correlation_order_count_and_abstention() {
        let request = decode_valid_request(&next_word_frame());
        let mut response = valid_empty_response();
        assert!(super::validate_response(&response, &request).is_ok());

        response.request_id = "other".to_owned();
        assert_eq!(
            super::validate_response(&response, &request),
            Err(ProtocolError::InvalidResponse)
        );

        let mut response = valid_empty_response();
        response.provider_revision = "provider-2".to_owned();
        assert_eq!(
            super::validate_response(&response, &request),
            Err(ProtocolError::InvalidResponse)
        );

        let mut response = valid_empty_response();
        response.candidates.push(CandidateWire {
            ordinal: 0,
            kind: WireKind::NextWord,
            range_bytes: [6, 6],
            expected: String::new(),
            replacement: "world".to_owned(),
            source: WireSource::Oasst2General,
        });
        response.abstain_reason = RequiredNullable::Null(());
        assert!(super::validate_response(&response, &request).is_ok());

        response.candidates[0].ordinal = 1;
        assert_eq!(
            super::validate_response(&response, &request),
            Err(ProtocolError::InvalidResponse)
        );
        response.candidates[0].ordinal = 0;

        response.candidates[0].range_bytes = [5, 6];
        assert_eq!(
            super::validate_response(&response, &request),
            Err(ProtocolError::InvalidResponse)
        );

        response.candidates[0].range_bytes = [6, 6];
        response.candidates[0].expected = "wrong".to_owned();
        assert_eq!(
            super::validate_response(&response, &request),
            Err(ProtocolError::InvalidResponse)
        );

        let mut response = valid_empty_response();
        response.abstain_reason = RequiredNullable::Null(());
        assert_eq!(
            super::validate_response(&response, &request),
            Err(ProtocolError::InvalidResponse)
        );

        let mut response = valid_empty_response();
        response.candidates = (0..17)
            .map(|ordinal| CandidateWire {
                ordinal,
                kind: WireKind::NextWord,
                range_bytes: [6, 6],
                expected: String::new(),
                replacement: "world".to_owned(),
                source: WireSource::Oasst2General,
            })
            .collect();
        response.abstain_reason = RequiredNullable::Null(());
        assert_eq!(
            super::validate_response(&response, &request),
            Err(ProtocolError::InvalidResponse)
        );

        let mut response = valid_empty_response();
        response.candidates = (0..49)
            .map(|ordinal| CandidateWire {
                ordinal,
                kind: WireKind::NextWord,
                range_bytes: [6, 6],
                expected: String::new(),
                replacement: "world".to_owned(),
                source: WireSource::Oasst2General,
            })
            .collect();
        response.abstain_reason = RequiredNullable::Null(());
        assert_eq!(
            super::validate_response(&response, &request),
            Err(ProtocolError::InvalidResponse)
        );

        let mut response = valid_empty_response();
        response.candidates.push(CandidateWire {
            ordinal: 0,
            kind: WireKind::NextWord,
            range_bytes: [6, 6],
            expected: String::new(),
            replacement: "world\n".to_owned(),
            source: WireSource::Oasst2General,
        });
        response.abstain_reason = RequiredNullable::Null(());
        assert_eq!(
            super::validate_response(&response, &request),
            Err(ProtocolError::InvalidResponse)
        );

        let mut response = valid_empty_response();
        response.candidates.push(CandidateWire {
            ordinal: 0,
            kind: WireKind::NextWord,
            range_bytes: [6, 6],
            expected: String::new(),
            replacement: "w".repeat(65),
            source: WireSource::Oasst2General,
        });
        response.abstain_reason = RequiredNullable::Null(());
        assert_eq!(
            super::validate_response(&response, &request),
            Err(ProtocolError::InvalidResponse)
        );
    }

    #[test]
    fn one_shot_output_is_one_bounded_response_and_preserves_empty_expected() {
        let request = next_word_frame();
        let mut output = Vec::new();
        run_jsonl_v1(
            Cursor::new(request),
            &mut output,
            "provider-1",
            None,
            CLAUDE_ADAPTER,
            RUNNING_TUI,
            |request| SuggestionBatch {
                request_id: request.snapshot().request_id().as_str().to_owned(),
                generation: request.snapshot().buffer_generation(),
                kind: request.kind(),
                candidates: vec![Suggestion::new(
                    SuggestionKind::NextWord,
                    SuggestionSource::Oasst2General,
                    TextEdit::new(6..6, "", "world"),
                    0,
                )],
                abstain_reason: None,
            },
        )
        .unwrap();

        assert_eq!(output.iter().filter(|byte| **byte == b'\n').count(), 1);
        assert_eq!(output.last(), Some(&b'\n'));
        assert!(output.len() <= MAX_RESPONSE_BYTES);
        let decoded_request = decode_valid_request(&next_word_frame());
        let response = decode_response(&output, &decoded_request).unwrap();
        assert_eq!(response.profile_revision, RequiredNullable::Null(()));
        assert_eq!(response.abstain_reason, RequiredNullable::Null(()));
        assert_eq!(response.candidates.len(), 1);
        assert_eq!(response.candidates[0].expected, "");
        assert_eq!(response.candidates[0].replacement, "world");
        assert_eq!(response.candidates[0].source, WireSource::Oasst2General);
        assert!(std::str::from_utf8(&output)
            .unwrap()
            .contains("\"expected\":\"\""));
    }

    #[test]
    fn empty_batch_requires_and_emits_a_known_abstain_reason() {
        let request = next_word_frame();
        let mut output = Vec::new();
        run_jsonl_v1(
            Cursor::new(request),
            &mut output,
            "provider-1",
            Some(12),
            CLAUDE_ADAPTER,
            RUNNING_TUI,
            |request| SuggestionBatch {
                request_id: request.snapshot().request_id().as_str().to_owned(),
                generation: request.snapshot().buffer_generation(),
                kind: request.kind(),
                candidates: Vec::new(),
                abstain_reason: Some(PredictionAbstainReason::NoCandidates),
            },
        )
        .unwrap();
        let decoded_request = decode_request(
            &next_word_frame(),
            "provider-1",
            Some(12),
            CLAUDE_ADAPTER,
            RUNNING_TUI,
        )
        .unwrap();
        let response = decode_response(&output, &decoded_request).unwrap();
        assert_eq!(
            response.profile_revision,
            RequiredNullable::Value("12".to_owned())
        );
        assert_eq!(
            response.abstain_reason,
            RequiredNullable::Value(WireAbstainReason::NoCandidates)
        );
    }
}
