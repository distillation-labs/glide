//! Typed, bounded contracts for deterministic prediction requests and results.
//!
//! This module is deliberately independent of terminal, application, and wire
//! state. Adapters capture a validated [`InputSnapshot`], then revalidate a
//! [`Suggestion`] against the current request before displaying or accepting
//! it. Phase 2 owns JSONL serialization; these types do not define a wire API.

use std::ops::Range;

/// Maximum UTF-8 bytes retained in one exact prompt snapshot.
const MAX_SNAPSHOT_BYTES: usize = 4 * 1024;
/// Maximum UTF-8 bytes in the context passed to a provider.
const MAX_CONTEXT_BYTES: usize = 256;
/// Maximum whitespace-delimited context tokens passed to a provider.
const MAX_CONTEXT_TOKENS: usize = 32;
/// Maximum UTF-8 bytes in a correction or single-token completion.
const MAX_TOKEN_BYTES: usize = 64;
/// Maximum UTF-8 bytes in a phrase continuation.
const MAX_PHRASE_BYTES: usize = 96;
/// Maximum number of added tokens in a phrase continuation.
const MAX_PHRASE_TOKENS: usize = 4;
/// Largest generation that can be represented exactly by a JSON number.
const MAX_SAFE_GENERATION: u64 = 9_007_199_254_740_991;

/// The distinct user-visible operation a suggestion performs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SuggestionKind {
    /// Replace one exact token; spell policy owns acceptance and protected terms.
    Correction,
    /// Replace an active token with a strict extension of its typed text.
    PrefixCompletion,
    /// Insert one word at a token boundary after explicit acceptance.
    NextWord,
    /// Insert a bounded multi-token continuation after explicit acceptance.
    PhraseCompletion,
}

/// Candidate origin, independent of the operation the candidate performs.
///
/// These variants match the planned Phase 2 response source values. Keeping
/// source separate from [`SuggestionKind`] preserves provenance without
/// implying that any source is valid for only one suggestion kind.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SuggestionSource {
    /// macOS `NSSpellChecker` candidate.
    NsspellChecker,
    /// Candidate selected or produced by Glide's deterministic policy.
    GlidePolicy,
    /// Candidate from the bundled OASST2-derived general asset.
    Oasst2General,
    /// Candidate from the bundled OASST2-derived code asset.
    Oasst2Code,
    /// Candidate explicitly added to the user's local profile.
    ProfileUser,
}

/// A planned adapter identity, kept separate from any live host state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum AdapterIdentity {
    /// Zsh line editor at the shell prompt.
    Zle,
    /// The planned Claude Code live-composer Mod adapter.
    ClaudeCodeMod,
    /// An InputMethodKit client session in an ordinary macOS text field.
    InputMethodKit,
    /// A separately selected external-editor composition surface.
    ExternalEditor,
}

/// The text surface for which a snapshot was captured.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Surface {
    /// A Zsh command or prompt being composed before launching a tool.
    ShellPrompt,
    /// A prompt inside an already-running terminal application.
    RunningTui,
    /// An ordinary macOS text field.
    MacTextField,
    /// A document owned by an external editor.
    Editor,
}

/// Validation failures for snapshots, requests, and candidate edits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ValidationError {
    /// The request ID is empty, oversized, or contains an unsupported byte.
    InvalidRequestId,
    /// A provider/configuration revision is malformed or out of bounds.
    InvalidRevision,
    /// The adapter and surface do not form one of the planned pairs.
    InvalidAdapterSurface,
    /// The generation is outside the exactly representable JSON integer range.
    InvalidGeneration,
    /// The exact prompt exceeds the snapshot byte limit or contains NUL.
    InvalidSnapshot,
    /// The cursor is outside the buffer or splits a UTF-8 code point.
    InvalidCursor,
    /// Context exceeds its UTF-8 byte limit, contains NUL, or is not snapshot-bound.
    InvalidContext,
    /// Context contains too many whitespace-delimited tokens.
    ContextTooLarge,
    /// The anchor range is outside the buffer or splits a UTF-8 code point.
    InvalidAnchor,
    /// The anchor does not match the requested operation or cover its full token.
    InvalidAnchorForKind,
    /// The request no longer matches the current immutable input state.
    StaleSnapshot,
    /// The suggestion kind differs from the request kind.
    KindMismatch,
    /// The edit range differs from the captured anchor.
    RangeMismatch,
    /// The edit's expected source text differs from the captured buffer.
    SourceMismatch,
    /// Candidate replacement is empty, contains NUL, or contains controls.
    InvalidReplacement,
    /// Candidate replacement exceeds the byte bound for its kind.
    ReplacementTooLarge,
    /// An anchored token exceeds the byte bound for its kind.
    TokenTooLarge,
    /// Candidate does not have the token count required by its kind.
    InvalidTokenCount,
    /// Candidate token is empty or outside its ASCII letter/apostrophe alphabet.
    InvalidTokenShape,
    /// Prefix completion fails to preserve and strictly extend the source.
    InvalidPrefixExtension,
    /// Insertion point is not a verified whitespace/token boundary.
    InvalidInsertionBoundary,
    /// An insertion would merge with adjacent text instead of separating it.
    MissingSeparator,
}

/// A validated, bounded identifier for one prediction request.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct RequestId(String);

impl RequestId {
    /// Creates an ID using the Phase 2 correlation-ID character and length set.
    pub(super) fn new(value: impl Into<String>) -> Result<Self, ValidationError> {
        let value = value.into();
        if value.is_empty() || value.len() > 64 || !value.bytes().all(is_revision_byte) {
            return Err(ValidationError::InvalidRequestId);
        }
        Ok(Self(value))
    }

    /// Returns the validated wire-safe correlation ID.
    pub(super) fn as_str(&self) -> &str {
        &self.0
    }
}

/// A validated, bounded provider or configuration revision.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Revision(String);

impl Revision {
    /// Creates a revision using the Phase 2 ASCII revision character set.
    pub(super) fn new(value: impl Into<String>) -> Result<Self, ValidationError> {
        let value = value.into();
        if value.is_empty() || value.len() > 128 || !value.bytes().all(is_revision_byte) {
            return Err(ValidationError::InvalidRevision);
        }
        Ok(Self(value))
    }

    /// Returns the validated revision value.
    pub(super) fn as_str(&self) -> &str {
        &self.0
    }
}

/// Exact immutable input and freshness metadata captured by one adapter.
///
/// Offsets are UTF-8 byte positions. `configuration_revision` must change
/// when the configured Glide executable identity, provider configuration, or
/// prediction mode changes. The type contains no terminal or application
/// handles and is never itself a permission to edit host text.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct InputSnapshot {
    buffer: String,
    cursor_byte: usize,
    request_id: RequestId,
    buffer_generation: u64,
    profile_revision: Option<u64>,
    provider_revision: Revision,
    configuration_revision: Revision,
    adapter: AdapterIdentity,
    surface: Surface,
}

impl InputSnapshot {
    /// Captures and validates an exact UTF-8 buffer and its freshness stamp.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        buffer: impl Into<String>,
        cursor_byte: usize,
        request_id: RequestId,
        buffer_generation: u64,
        profile_revision: Option<u64>,
        provider_revision: Revision,
        configuration_revision: Revision,
        adapter: AdapterIdentity,
        surface: Surface,
    ) -> Result<Self, ValidationError> {
        let buffer = buffer.into();
        if buffer.len() > MAX_SNAPSHOT_BYTES || buffer.contains('\0') {
            return Err(ValidationError::InvalidSnapshot);
        }
        if cursor_byte > buffer.len() || !buffer.is_char_boundary(cursor_byte) {
            return Err(ValidationError::InvalidCursor);
        }
        if buffer_generation > MAX_SAFE_GENERATION {
            return Err(ValidationError::InvalidGeneration);
        }
        if !valid_adapter_surface(adapter, surface) {
            return Err(ValidationError::InvalidAdapterSurface);
        }

        Ok(Self {
            buffer,
            cursor_byte,
            request_id,
            buffer_generation,
            profile_revision,
            provider_revision,
            configuration_revision,
            adapter,
            surface,
        })
    }

    /// Returns the exact captured UTF-8 buffer.
    pub(super) fn buffer(&self) -> &str {
        &self.buffer
    }

    /// Returns the captured UTF-8 byte cursor.
    pub(super) fn cursor_byte(&self) -> usize {
        self.cursor_byte
    }

    /// Returns the captured request correlation ID.
    pub(super) fn request_id(&self) -> &RequestId {
        &self.request_id
    }

    /// Returns the monotonic buffer generation captured by the adapter.
    pub(super) fn buffer_generation(&self) -> u64 {
        self.buffer_generation
    }

    /// Returns the captured persisted profile revision, when profiles exist.
    pub(super) fn profile_revision(&self) -> Option<u64> {
        self.profile_revision
    }

    /// Returns the captured provider data revision.
    pub(super) fn provider_revision(&self) -> &Revision {
        &self.provider_revision
    }

    /// Returns the captured executable/provider/configuration revision.
    pub(super) fn configuration_revision(&self) -> &Revision {
        &self.configuration_revision
    }

    /// Returns the planned host adapter identity.
    pub(super) fn adapter(&self) -> AdapterIdentity {
        self.adapter
    }

    /// Returns the text surface for which this snapshot was captured.
    pub(super) fn surface(&self) -> Surface {
        self.surface
    }
}

/// A request's kind-specific anchor and bounded left context.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct SuggestionRequest {
    kind: SuggestionKind,
    snapshot: InputSnapshot,
    anchor: Range<usize>,
    context: String,
}

impl SuggestionRequest {
    /// Creates a request and validates its anchor and bounded context.
    pub(super) fn new(
        kind: SuggestionKind,
        snapshot: InputSnapshot,
        anchor: Range<usize>,
        context: impl Into<String>,
    ) -> Result<Self, ValidationError> {
        validate_range(&snapshot.buffer, &anchor).map_err(|_| ValidationError::InvalidAnchor)?;

        let context = context.into();
        if context.len() > MAX_CONTEXT_BYTES || context.contains('\0') {
            return Err(ValidationError::InvalidContext);
        }
        if context.split_whitespace().count() > MAX_CONTEXT_TOKENS {
            return Err(ValidationError::ContextTooLarge);
        }
        let prefix = snapshot
            .buffer
            .get(..anchor.start)
            .ok_or(ValidationError::InvalidAnchor)?;
        if !prefix.ends_with(&context) {
            return Err(ValidationError::InvalidContext);
        }
        validate_anchor_for_kind(kind, &snapshot, &anchor)?;

        Ok(Self {
            kind,
            snapshot,
            anchor,
            context,
        })
    }

    /// Returns the operation requested from a provider.
    pub(super) fn kind(&self) -> SuggestionKind {
        self.kind
    }

    /// Returns the exact captured input state.
    pub(super) fn snapshot(&self) -> &InputSnapshot {
        &self.snapshot
    }

    /// Returns the UTF-8 byte anchor, with an exclusive end.
    pub(super) fn anchor(&self) -> Range<usize> {
        self.anchor.clone()
    }

    /// Returns the bounded context supplied to a provider.
    pub(super) fn context(&self) -> &str {
        &self.context
    }

    /// Rejects results after any captured input, request, or revision changes.
    pub(super) fn ensure_fresh_against(&self, current: &Self) -> Result<(), ValidationError> {
        if self == current {
            Ok(())
        } else {
            Err(ValidationError::StaleSnapshot)
        }
    }
}

/// A single exact UTF-8 text edit against one immutable snapshot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct TextEdit {
    /// UTF-8 byte range in the exact request buffer; the end is exclusive.
    range: Range<usize>,
    /// Exact source substring expected at `range` (empty for insertion).
    expected: String,
    /// Text to replace the range with, or insert at a zero-width range.
    replacement: String,
}

impl TextEdit {
    /// Describes an edit; source and kind policy are checked against a request.
    pub(super) fn new(
        range: Range<usize>,
        expected: impl Into<String>,
        replacement: impl Into<String>,
    ) -> Self {
        Self {
            range,
            expected: expected.into(),
            replacement: replacement.into(),
        }
    }

    /// Returns the edit's UTF-8 byte range, with an exclusive end.
    pub(super) fn range(&self) -> Range<usize> {
        self.range.clone()
    }

    /// Returns the exact source substring required by this edit.
    pub(super) fn expected(&self) -> &str {
        &self.expected
    }

    /// Returns the replacement text.
    pub(super) fn replacement(&self) -> &str {
        &self.replacement
    }
}

/// A candidate operation and its deterministic ordering rank.
///
/// Rank orders candidates only. It is not a calibrated confidence value and
/// does not authorize automatic application. Prediction acceptance remains
/// explicit, while correction eligibility remains owned by spell policy.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Suggestion {
    kind: SuggestionKind,
    source: SuggestionSource,
    edit: TextEdit,
    rank: u8,
}

impl Suggestion {
    /// Creates a candidate. Call [`Suggestion::validate_for`] before exposure.
    pub(super) fn new(
        kind: SuggestionKind,
        source: SuggestionSource,
        edit: TextEdit,
        rank: u8,
    ) -> Self {
        Self {
            kind,
            source,
            edit,
            rank,
        }
    }

    /// Validates shape and source, not correction eligibility, protected terms, or apply permission.
    pub(super) fn validate_for(&self, request: &SuggestionRequest) -> Result<(), ValidationError> {
        if self.kind != request.kind {
            return Err(ValidationError::KindMismatch);
        }
        validate_range(&request.snapshot.buffer, &self.edit.range)
            .map_err(|_| ValidationError::InvalidAnchor)?;
        if self.edit.range != request.anchor {
            return Err(ValidationError::RangeMismatch);
        }
        let source = request
            .snapshot
            .buffer
            .get(self.edit.range.clone())
            .ok_or(ValidationError::InvalidAnchor)?;
        if source != self.edit.expected {
            return Err(ValidationError::SourceMismatch);
        }
        if self.edit.replacement.is_empty()
            || self.edit.replacement.contains('\0')
            || self.edit.replacement.chars().any(char::is_control)
        {
            return Err(ValidationError::InvalidReplacement);
        }

        match self.kind {
            SuggestionKind::Correction => {
                validate_ascii_token(&self.edit.expected, MAX_TOKEN_BYTES, 1)?;
                validate_ascii_token(&self.edit.replacement, MAX_TOKEN_BYTES, 1)?;
            }
            SuggestionKind::PrefixCompletion => {
                validate_ascii_token(&self.edit.expected, MAX_TOKEN_BYTES, 2)?;
                validate_ascii_token(&self.edit.replacement, MAX_TOKEN_BYTES, 2)?;
                let typed_prefix = request
                    .snapshot
                    .buffer
                    .get(request.anchor.start..request.snapshot.cursor_byte)
                    .ok_or(ValidationError::InvalidAnchor)?;
                if self.edit.replacement.len() <= self.edit.expected.len()
                    || !self.edit.replacement.starts_with(&self.edit.expected)
                    || !self.edit.replacement.starts_with(typed_prefix)
                {
                    return Err(ValidationError::InvalidPrefixExtension);
                }
            }
            SuggestionKind::NextWord => {
                validate_inserted_text(&request.snapshot, &self.edit, 1, 1, MAX_TOKEN_BYTES)?;
            }
            SuggestionKind::PhraseCompletion => {
                validate_inserted_text(
                    &request.snapshot,
                    &self.edit,
                    2,
                    MAX_PHRASE_TOKENS,
                    MAX_PHRASE_BYTES,
                )?;
            }
        }

        Ok(())
    }

    /// Returns the distinct operation represented by this candidate.
    pub(super) fn kind(&self) -> SuggestionKind {
        self.kind
    }

    /// Returns the candidate's provenance without inferring it from its kind.
    pub(super) fn source(&self) -> SuggestionSource {
        self.source
    }

    /// Returns the exact edit to revalidate at display and acceptance time.
    pub(super) fn edit(&self) -> &TextEdit {
        &self.edit
    }

    /// Returns the deterministic zero-based ordering rank, not confidence.
    pub(super) fn rank(&self) -> u8 {
        self.rank
    }
}

fn is_revision_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-')
}

fn valid_adapter_surface(adapter: AdapterIdentity, surface: Surface) -> bool {
    matches!(
        (adapter, surface),
        (AdapterIdentity::Zle, Surface::ShellPrompt)
            | (AdapterIdentity::ClaudeCodeMod, Surface::RunningTui)
            | (AdapterIdentity::InputMethodKit, Surface::MacTextField)
            | (AdapterIdentity::ExternalEditor, Surface::Editor)
    )
}

fn validate_range(buffer: &str, range: &Range<usize>) -> Result<(), ValidationError> {
    if range.start > range.end
        || range.end > buffer.len()
        || !buffer.is_char_boundary(range.start)
        || !buffer.is_char_boundary(range.end)
    {
        return Err(ValidationError::InvalidAnchor);
    }
    Ok(())
}

fn validate_anchor_for_kind(
    kind: SuggestionKind,
    snapshot: &InputSnapshot,
    anchor: &Range<usize>,
) -> Result<(), ValidationError> {
    let expected = snapshot
        .buffer
        .get(anchor.clone())
        .ok_or(ValidationError::InvalidAnchor)?;

    match kind {
        SuggestionKind::Correction => {
            if anchor.is_empty()
                || snapshot.cursor_byte < anchor.start
                || snapshot.cursor_byte > anchor.end
                || touches_adjacent_ascii_word_byte(&snapshot.buffer, anchor)
            {
                return Err(ValidationError::InvalidAnchorForKind);
            }
            validate_ascii_token(expected, MAX_TOKEN_BYTES, 1)
        }
        SuggestionKind::PrefixCompletion => {
            if anchor.is_empty()
                || snapshot.cursor_byte != anchor.end
                || touches_adjacent_ascii_word_byte(&snapshot.buffer, anchor)
            {
                return Err(ValidationError::InvalidAnchorForKind);
            }
            validate_ascii_token(expected, MAX_TOKEN_BYTES, 2)
        }
        SuggestionKind::NextWord | SuggestionKind::PhraseCompletion => {
            if !anchor.is_empty()
                || anchor.start != snapshot.cursor_byte
                || !is_token_boundary(&snapshot.buffer, snapshot.cursor_byte)
            {
                return Err(ValidationError::InvalidInsertionBoundary);
            }
            Ok(())
        }
    }
}

fn validate_ascii_token(
    text: &str,
    max_bytes: usize,
    min_bytes: usize,
) -> Result<(), ValidationError> {
    if text.len() > max_bytes {
        return Err(ValidationError::TokenTooLarge);
    }
    if text.len() < min_bytes
        || !text.bytes().all(is_ascii_word_byte)
        || !text.bytes().any(|byte| byte.is_ascii_alphabetic())
    {
        return Err(ValidationError::InvalidTokenShape);
    }
    Ok(())
}

fn is_ascii_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'\''
}

fn touches_adjacent_ascii_word_byte(buffer: &str, range: &Range<usize>) -> bool {
    let bytes = buffer.as_bytes();
    range
        .start
        .checked_sub(1)
        .and_then(|index| bytes.get(index))
        .is_some_and(|byte| is_ascii_word_byte(*byte))
        || bytes
            .get(range.end)
            .is_some_and(|byte| is_ascii_word_byte(*byte))
}

fn validate_inserted_text(
    snapshot: &InputSnapshot,
    edit: &TextEdit,
    min_tokens: usize,
    max_tokens: usize,
    max_bytes: usize,
) -> Result<(), ValidationError> {
    if !edit.range.is_empty()
        || edit.range.start != snapshot.cursor_byte
        || !edit.expected.is_empty()
    {
        return Err(ValidationError::InvalidAnchorForKind);
    }
    if edit.replacement.len() > max_bytes {
        return Err(ValidationError::ReplacementTooLarge);
    }
    let tokens = validate_inserted_tokens(&edit.replacement)?;
    let token_count = tokens.len();
    if token_count < min_tokens || token_count > max_tokens {
        return Err(ValidationError::InvalidTokenCount);
    }

    let before = snapshot.buffer[..snapshot.cursor_byte].chars().next_back();
    let after = snapshot.buffer[snapshot.cursor_byte..].chars().next();
    if before.is_some_and(|character| !character.is_whitespace())
        && !edit.replacement.starts_with(' ')
        || after.is_some_and(|character| !character.is_whitespace())
            && !edit.replacement.ends_with(' ')
    {
        return Err(ValidationError::MissingSeparator);
    }
    Ok(())
}

fn validate_inserted_tokens(text: &str) -> Result<Vec<&str>, ValidationError> {
    if text
        .chars()
        .any(|character| character.is_whitespace() && character != ' ')
    {
        return Err(ValidationError::InvalidTokenShape);
    }

    let mut content = text;
    if let Some(without_leading_separator) = content.strip_prefix(' ') {
        content = without_leading_separator;
    }
    if let Some(without_trailing_separator) = content.strip_suffix(' ') {
        content = without_trailing_separator;
    }
    if content.is_empty()
        || content.starts_with(' ')
        || content.ends_with(' ')
        || content.contains("  ")
    {
        return Err(ValidationError::InvalidTokenShape);
    }

    let tokens: Vec<_> = content.split(' ').collect();
    for token in &tokens {
        validate_ascii_token(token, MAX_TOKEN_BYTES, 1)?;
    }
    Ok(tokens)
}

fn is_token_boundary(buffer: &str, cursor_byte: usize) -> bool {
    let after = buffer[cursor_byte..].chars().next();
    after.map_or(true, char::is_whitespace)
}

#[cfg(test)]
mod tests {
    use super::{
        AdapterIdentity, InputSnapshot, RequestId, Revision, Suggestion, SuggestionKind,
        SuggestionRequest, SuggestionSource, Surface, TextEdit, ValidationError,
    };

    fn snapshot(buffer: &str, cursor_byte: usize) -> InputSnapshot {
        InputSnapshot::new(
            buffer,
            cursor_byte,
            RequestId::new("req-1").unwrap(),
            7,
            Some(3),
            Revision::new("provider-1").unwrap(),
            Revision::new("config-1").unwrap(),
            AdapterIdentity::Zle,
            Surface::ShellPrompt,
        )
        .unwrap()
    }

    fn request(
        kind: SuggestionKind,
        buffer: &str,
        cursor_byte: usize,
        anchor: std::ops::Range<usize>,
    ) -> SuggestionRequest {
        let context = &buffer[..anchor.start];
        SuggestionRequest::new(kind, snapshot(buffer, cursor_byte), anchor, context).unwrap()
    }

    #[test]
    fn validates_exact_exclusive_utf8_ranges_and_source_text() {
        let request = request(SuggestionKind::Correction, "é bad", 6, 3..6);
        let valid = Suggestion::new(
            SuggestionKind::Correction,
            SuggestionSource::GlidePolicy,
            TextEdit::new(3..6, "bad", "bed"),
            0,
        );
        assert_eq!(valid.validate_for(&request), Ok(()));
        assert_eq!(valid.edit().range(), 3..6);

        let wrong_source = Suggestion::new(
            SuggestionKind::Correction,
            SuggestionSource::NsspellChecker,
            TextEdit::new(3..6, "bed", "bad"),
            0,
        );
        assert_eq!(
            wrong_source.validate_for(&request),
            Err(ValidationError::SourceMismatch)
        );

        let split_codepoint = Suggestion::new(
            SuggestionKind::Correction,
            SuggestionSource::GlidePolicy,
            TextEdit::new(0..1, "é", "bad"),
            0,
        );
        assert_eq!(
            split_codepoint.validate_for(&request),
            Err(ValidationError::InvalidAnchor)
        );
    }

    #[test]
    fn rejects_a_cursor_that_splits_a_utf8_code_point() {
        assert_eq!(
            InputSnapshot::new(
                "é",
                1,
                RequestId::new("req-1").unwrap(),
                1,
                None,
                Revision::new("provider-1").unwrap(),
                Revision::new("config-1").unwrap(),
                AdapterIdentity::Zle,
                Surface::ShellPrompt,
            ),
            Err(ValidationError::InvalidCursor)
        );
    }

    #[test]
    fn prefix_completion_preserves_and_extends_the_typed_prefix() {
        let request = request(SuggestionKind::PrefixCompletion, "hel", 3, 0..3);
        let valid = Suggestion::new(
            SuggestionKind::PrefixCompletion,
            SuggestionSource::Oasst2General,
            TextEdit::new(0..3, "hel", "hello"),
            0,
        );
        assert_eq!(valid.validate_for(&request), Ok(()));

        for replacement in ["hel", "he", "world"] {
            let invalid = Suggestion::new(
                SuggestionKind::PrefixCompletion,
                SuggestionSource::Oasst2Code,
                TextEdit::new(0..3, "hel", replacement),
                0,
            );
            assert_eq!(
                invalid.validate_for(&request),
                Err(ValidationError::InvalidPrefixExtension)
            );
        }

        assert_eq!(
            SuggestionRequest::new(
                SuggestionKind::PrefixCompletion,
                snapshot("hello", 2),
                0..5,
                "",
            ),
            Err(ValidationError::InvalidAnchorForKind)
        );
    }

    #[test]
    fn correction_and_prefix_anchors_cover_the_adjacent_ascii_token() {
        assert_eq!(
            SuggestionRequest::new(
                SuggestionKind::Correction,
                snapshot("computer", 2),
                0..2,
                "",
            ),
            Err(ValidationError::InvalidAnchorForKind)
        );
        assert_eq!(
            SuggestionRequest::new(
                SuggestionKind::PrefixCompletion,
                snapshot("computer", 2),
                0..2,
                "",
            ),
            Err(ValidationError::InvalidAnchorForKind)
        );
        assert_eq!(
            SuggestionRequest::new(
                SuggestionKind::Correction,
                snapshot("computer", 6),
                2..8,
                "co",
            ),
            Err(ValidationError::InvalidAnchorForKind)
        );
    }

    #[test]
    fn context_must_be_a_suffix_of_the_snapshot_prefix() {
        let request = SuggestionRequest::new(
            SuggestionKind::Correction,
            snapshot("install qdr", 11),
            8..11,
            "install ",
        )
        .unwrap();
        assert_eq!(request.context(), "install ");

        let bounded_suffix = SuggestionRequest::new(
            SuggestionKind::Correction,
            snapshot("install qdr", 11),
            8..11,
            "tall ",
        )
        .unwrap();
        assert_eq!(bounded_suffix.context(), "tall ");

        assert_eq!(
            SuggestionRequest::new(
                SuggestionKind::Correction,
                snapshot("qdr", 3),
                0..3,
                "install ",
            ),
            Err(ValidationError::InvalidContext)
        );
    }

    #[test]
    fn rejects_non_ascii_punctuation_and_path_candidate_tokens() {
        let request = request(SuggestionKind::Correction, "bad", 3, 0..3);
        for replacement in ["bad!", "path/to", "bäd"] {
            let invalid = Suggestion::new(
                SuggestionKind::Correction,
                SuggestionSource::GlidePolicy,
                TextEdit::new(0..3, "bad", replacement),
                0,
            );
            assert_eq!(
                invalid.validate_for(&request),
                Err(ValidationError::InvalidTokenShape)
            );
        }
    }

    #[test]
    fn accepts_ascii_apostrophe_completion_candidate() {
        let request = request(SuggestionKind::PrefixCompletion, "don't", 5, 0..5);
        let candidate = Suggestion::new(
            SuggestionKind::PrefixCompletion,
            SuggestionSource::Oasst2Code,
            TextEdit::new(0..5, "don't", "don'ts"),
            0,
        );
        assert_eq!(candidate.validate_for(&request), Ok(()));
    }

    #[test]
    fn source_is_metadata_independent_of_suggestion_kind() {
        let sources = [
            SuggestionSource::NsspellChecker,
            SuggestionSource::GlidePolicy,
            SuggestionSource::Oasst2General,
            SuggestionSource::Oasst2Code,
            SuggestionSource::ProfileUser,
        ];
        for source in sources {
            let suggestion = Suggestion::new(
                SuggestionKind::NextWord,
                source,
                TextEdit::new(0..0, "", "word"),
                0,
            );
            assert_eq!(suggestion.kind(), SuggestionKind::NextWord);
            assert_eq!(suggestion.source(), source);
        }
    }

    #[test]
    fn insertion_kinds_require_a_boundary_and_their_token_shape() {
        let next_word = request(SuggestionKind::NextWord, "hello ", 6, 6..6);
        let valid_word = Suggestion::new(
            SuggestionKind::NextWord,
            SuggestionSource::Oasst2General,
            TextEdit::new(6..6, "", "world"),
            1,
        );
        assert_eq!(valid_word.validate_for(&next_word), Ok(()));

        let invalid_boundary =
            SuggestionRequest::new(SuggestionKind::NextWord, snapshot("hello", 2), 2..2, "");
        assert_eq!(
            invalid_boundary,
            Err(ValidationError::InvalidInsertionBoundary)
        );

        let phrase = request(SuggestionKind::PhraseCompletion, "hello", 5, 5..5);
        let valid_phrase = Suggestion::new(
            SuggestionKind::PhraseCompletion,
            SuggestionSource::Oasst2General,
            TextEdit::new(5..5, "", " world again"),
            2,
        );
        assert_eq!(valid_phrase.validate_for(&phrase), Ok(()));

        let one_token_phrase = Suggestion::new(
            SuggestionKind::PhraseCompletion,
            SuggestionSource::Oasst2General,
            TextEdit::new(5..5, "", " world"),
            2,
        );
        assert_eq!(
            one_token_phrase.validate_for(&phrase),
            Err(ValidationError::InvalidTokenCount)
        );

        let oversized_phrase = Suggestion::new(
            SuggestionKind::PhraseCompletion,
            SuggestionSource::Oasst2General,
            TextEdit::new(5..5, "", " one two three four five"),
            2,
        );
        assert_eq!(
            oversized_phrase.validate_for(&phrase),
            Err(ValidationError::InvalidTokenCount)
        );

        let before_whitespace = request(SuggestionKind::NextWord, "hello world", 5, 5..5);
        assert_eq!(before_whitespace.anchor(), 5..5);

        for kind in [SuggestionKind::NextWord, SuggestionKind::PhraseCompletion] {
            assert_eq!(
                SuggestionRequest::new(kind, snapshot("hello world", 6), 6..6, "hello "),
                Err(ValidationError::InvalidInsertionBoundary)
            );
        }
    }

    #[test]
    fn inserted_words_and_phrase_tokens_must_be_ascii_words() {
        let next_word = request(SuggestionKind::NextWord, "hello ", 6, 6..6);
        let punctuation = Suggestion::new(
            SuggestionKind::NextWord,
            SuggestionSource::Oasst2General,
            TextEdit::new(6..6, "", ";"),
            0,
        );
        assert_eq!(
            punctuation.validate_for(&next_word),
            Err(ValidationError::InvalidTokenShape)
        );

        let phrase = request(SuggestionKind::PhraseCompletion, "hello", 5, 5..5);
        for replacement in [" world;", " world\u{00a0}again", " world  again", " café"] {
            let invalid = Suggestion::new(
                SuggestionKind::PhraseCompletion,
                SuggestionSource::Oasst2General,
                TextEdit::new(5..5, "", replacement),
                0,
            );
            assert_eq!(
                invalid.validate_for(&phrase),
                Err(ValidationError::InvalidTokenShape),
                "accepted malformed inserted text {replacement:?}"
            );
        }
    }

    #[test]
    fn rejects_wrong_kind_empty_replacement_and_missing_separator() {
        let request = request(SuggestionKind::NextWord, "hello", 5, 5..5);
        let wrong_kind = Suggestion::new(
            SuggestionKind::PhraseCompletion,
            SuggestionSource::Oasst2General,
            TextEdit::new(5..5, "", " world now"),
            0,
        );
        assert_eq!(
            wrong_kind.validate_for(&request),
            Err(ValidationError::KindMismatch)
        );

        let empty = Suggestion::new(
            SuggestionKind::NextWord,
            SuggestionSource::Oasst2General,
            TextEdit::new(5..5, "", ""),
            0,
        );
        assert_eq!(
            empty.validate_for(&request),
            Err(ValidationError::InvalidReplacement)
        );

        let missing_separator = Suggestion::new(
            SuggestionKind::NextWord,
            SuggestionSource::Oasst2General,
            TextEdit::new(5..5, "", "world"),
            0,
        );
        assert_eq!(
            missing_separator.validate_for(&request),
            Err(ValidationError::MissingSeparator)
        );
    }

    #[test]
    fn rejects_stale_requests_even_when_the_buffer_matches() {
        let original = request(SuggestionKind::NextWord, "hello ", 6, 6..6);
        let mut newer_snapshot = snapshot("hello ", 6);
        newer_snapshot.buffer_generation = 8;
        let newer =
            SuggestionRequest::new(SuggestionKind::NextWord, newer_snapshot, 6..6, "hello ")
                .unwrap();
        assert_eq!(
            original.ensure_fresh_against(&newer),
            Err(ValidationError::StaleSnapshot)
        );
        assert_eq!(original.ensure_fresh_against(&original), Ok(()));
    }

    #[test]
    fn enforces_snapshot_context_revision_and_adapter_bounds() {
        let oversized = "x".repeat(4 * 1024 + 1);
        assert_eq!(
            InputSnapshot::new(
                oversized,
                0,
                RequestId::new("req-1").unwrap(),
                1,
                None,
                Revision::new("provider-1").unwrap(),
                Revision::new("config-1").unwrap(),
                AdapterIdentity::Zle,
                Surface::ShellPrompt,
            ),
            Err(ValidationError::InvalidSnapshot)
        );

        assert_eq!(
            SuggestionRequest::new(
                SuggestionKind::NextWord,
                snapshot("", 0),
                0..0,
                "word ".repeat(33),
            ),
            Err(ValidationError::ContextTooLarge)
        );

        assert_eq!(
            InputSnapshot::new(
                "hello",
                2,
                RequestId::new("req-1").unwrap(),
                1,
                None,
                Revision::new("provider-1").unwrap(),
                Revision::new("config-1").unwrap(),
                AdapterIdentity::ClaudeCodeMod,
                Surface::ShellPrompt,
            ),
            Err(ValidationError::InvalidAdapterSurface)
        );

        assert_eq!(
            RequestId::new("contains space"),
            Err(ValidationError::InvalidRequestId)
        );
        assert_eq!(
            Revision::new("bad/revision"),
            Err(ValidationError::InvalidRevision)
        );
    }

    #[test]
    fn rank_is_ordering_only_and_is_not_exposed_as_confidence() {
        let suggestion = Suggestion::new(
            SuggestionKind::NextWord,
            SuggestionSource::Oasst2General,
            TextEdit::new(0..0, "", "hello"),
            3,
        );
        assert_eq!(suggestion.rank(), 3);
    }
}
