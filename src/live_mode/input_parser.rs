//! Incremental parser for host keystrokes and terminal escape sequences.
//!
//! Input is retained only until complete enough to classify, with bounded buffering
//! so malformed sequences cannot grow without limit.

use crate::diagnostics::Error;

const ESCAPE_LIMIT: usize = 64;

/// Result of one non-blocking input read window.
#[derive(Debug, Eq, PartialEq)]
pub(super) enum InputPoll {
    Bytes(Vec<u8>),
    Timeout,
    Closed,
}

/// Semantic action inferred for an input byte sequence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum InputAction {
    Insert(char),
    Tab,
    Space,
    Enter,
    Backspace,
    CtrlC,
    Left,
    Right,
    Delete,
    Home,
    End,
    /// A terminal-generated response (for example a device-attributes reply).
    /// These bytes are not user edits, so tracked line state is preserved.
    Ignore,
    Unknown,
}

/// Original bytes paired with the action used to update tracked line state.
#[derive(Debug, Eq, PartialEq)]
pub(super) struct InputEvent {
    pub(super) bytes: Vec<u8>,
    pub(super) action: InputAction,
}

/// Maintains partial escape, control-string, and bracketed-paste state.
#[derive(Debug, Default)]
pub(super) struct InputParser {
    state: ParserState,
}

#[derive(Debug, Default)]
enum ParserState {
    #[default]
    Ground,
    Escape(Vec<u8>),
    Csi {
        bytes: Vec<u8>,
        overflowed: bool,
    },
    Ss3 {
        bytes: Vec<u8>,
        overflowed: bool,
    },
    ControlString {
        kind: ControlStringKind,
        escaped: bool,
    },
    Paste {
        pending: Vec<u8>,
    },
}

#[derive(Clone, Copy, Debug, Default)]
enum ControlStringKind {
    #[default]
    Osc,
    Other,
}

impl InputParser {
    /// Consumes one byte and emits each sequence that became classifiable.
    pub(super) fn push(&mut self, byte: u8) -> Vec<InputEvent> {
        let state = std::mem::take(&mut self.state);
        match state {
            ParserState::Ground => self.push_ground(byte),
            ParserState::Escape(mut bytes) => {
                bytes.push(byte);
                match byte {
                    b'[' => {
                        self.state = ParserState::Csi {
                            bytes,
                            overflowed: false,
                        };
                        Vec::new()
                    }
                    b'O' => {
                        self.state = ParserState::Ss3 {
                            bytes,
                            overflowed: false,
                        };
                        Vec::new()
                    }
                    b']' => {
                        self.state = ParserState::ControlString {
                            kind: ControlStringKind::Osc,
                            escaped: false,
                        };
                        vec![event(bytes, InputAction::Ignore)]
                    }
                    b'P' | b'_' | b'^' => {
                        self.state = ParserState::ControlString {
                            kind: ControlStringKind::Other,
                            escaped: false,
                        };
                        vec![event(bytes, InputAction::Ignore)]
                    }
                    _ => {
                        self.state = ParserState::Ground;
                        vec![event(bytes, InputAction::Unknown)]
                    }
                }
            }
            ParserState::Csi {
                mut bytes,
                mut overflowed,
            } => {
                if overflowed {
                    if is_csi_final(byte) {
                        self.state = ParserState::Ground;
                    } else {
                        self.state = ParserState::Csi {
                            bytes: Vec::new(),
                            overflowed: true,
                        };
                    }
                    return vec![event(vec![byte], InputAction::Unknown)];
                }

                bytes.push(byte);
                if is_csi_final(byte) {
                    self.state = if bytes.as_slice() == b"\x1b[200~" {
                        ParserState::Paste {
                            pending: Vec::new(),
                        }
                    } else {
                        ParserState::Ground
                    };
                    let action = match bytes.as_slice() {
                        b"\x1b[D" => InputAction::Left,
                        b"\x1b[C" => InputAction::Right,
                        b"\x1b[3~" => InputAction::Delete,
                        b"\x1b[H" => InputAction::Home,
                        b"\x1b[F" => InputAction::End,
                        seq if is_terminal_response(seq) => InputAction::Ignore,
                        seq => kitty_plain_key(seq).unwrap_or(InputAction::Unknown),
                    };
                    vec![event(bytes, action)]
                } else if bytes.len() >= ESCAPE_LIMIT {
                    overflowed = true;
                    self.state = ParserState::Csi {
                        bytes: Vec::new(),
                        overflowed,
                    };
                    vec![event(bytes, InputAction::Unknown)]
                } else {
                    self.state = ParserState::Csi { bytes, overflowed };
                    Vec::new()
                }
            }
            ParserState::Ss3 {
                mut bytes,
                mut overflowed,
            } => {
                if overflowed {
                    if is_csi_final(byte) {
                        self.state = ParserState::Ground;
                    } else {
                        self.state = ParserState::Ss3 {
                            bytes: Vec::new(),
                            overflowed: true,
                        };
                    }
                    return vec![event(vec![byte], InputAction::Unknown)];
                }

                bytes.push(byte);
                if is_csi_final(byte) {
                    self.state = ParserState::Ground;
                    let action = match bytes.as_slice() {
                        b"\x1bOH" => InputAction::Home,
                        b"\x1bOF" => InputAction::End,
                        _ => InputAction::Unknown,
                    };
                    vec![event(bytes, action)]
                } else if bytes.len() >= ESCAPE_LIMIT {
                    overflowed = true;
                    self.state = ParserState::Ss3 {
                        bytes: Vec::new(),
                        overflowed,
                    };
                    vec![event(bytes, InputAction::Unknown)]
                } else {
                    self.state = ParserState::Ss3 { bytes, overflowed };
                    Vec::new()
                }
            }
            ParserState::ControlString { kind, escaped } => {
                self.state = if (escaped && byte == b'\\')
                    || (matches!(kind, ControlStringKind::Osc) && byte == 0x07)
                {
                    ParserState::Ground
                } else {
                    ParserState::ControlString {
                        kind,
                        escaped: byte == 0x1b,
                    }
                };
                vec![event(vec![byte], InputAction::Ignore)]
            }
            ParserState::Paste { mut pending } => {
                const END: &[u8] = b"\x1b[201~";
                pending.push(byte);
                let mut released = Vec::new();
                while !END.starts_with(&pending) {
                    released.push(pending.remove(0));
                }
                if pending == END {
                    released.extend(pending);
                    self.state = ParserState::Ground;
                } else {
                    self.state = ParserState::Paste { pending };
                }
                if released.is_empty() {
                    Vec::new()
                } else {
                    vec![event(released, InputAction::Unknown)]
                }
            }
        }
    }

    /// Flushes ambiguous non-paste escape state after an input polling timeout.
    pub(super) fn timeout(&mut self) -> Option<InputEvent> {
        let state = std::mem::take(&mut self.state);
        match state {
            ParserState::Escape(bytes) => {
                self.state = ParserState::Ground;
                Some(event(bytes, InputAction::Unknown))
            }
            ParserState::Csi {
                bytes,
                overflowed: false,
            }
            | ParserState::Ss3 {
                bytes,
                overflowed: false,
            } => {
                self.state = ParserState::Ground;
                Some(event(bytes, InputAction::Unknown))
            }
            ParserState::Paste { pending } => {
                self.state = ParserState::Paste { pending };
                None
            }
            ParserState::Csi {
                overflowed: true, ..
            }
            | ParserState::Ss3 {
                overflowed: true, ..
            } => {
                self.state = ParserState::Ground;
                None
            }
            state => {
                self.state = state;
                None
            }
        }
    }

    /// Flushes pending bytes retained by an incomplete sequence at end of input.
    pub(super) fn close(&mut self) -> Option<InputEvent> {
        let state = std::mem::take(&mut self.state);
        let bytes = match state {
            ParserState::Escape(bytes)
            | ParserState::Csi {
                bytes,
                overflowed: false,
            }
            | ParserState::Ss3 {
                bytes,
                overflowed: false,
            } => bytes,
            ParserState::Paste { pending } => pending,
            ParserState::Ground
            | ParserState::Csi {
                overflowed: true, ..
            }
            | ParserState::Ss3 {
                overflowed: true, ..
            }
            | ParserState::ControlString { .. } => Vec::new(),
        };
        (!bytes.is_empty()).then(|| event(bytes, InputAction::Unknown))
    }

    fn push_ground(&mut self, byte: u8) -> Vec<InputEvent> {
        if byte == 0x1b {
            self.state = ParserState::Escape(vec![byte]);
            return Vec::new();
        }

        let action = match byte {
            b'\t' => InputAction::Tab,
            b' ' => InputAction::Space,
            b'\r' | b'\n' => InputAction::Enter,
            0x08 | 0x7f => InputAction::Backspace,
            0x03 => InputAction::CtrlC,
            0x21..=0x7e => InputAction::Insert(byte as char),
            _ => InputAction::Unknown,
        };
        vec![event(vec![byte], action)]
    }
}

fn is_csi_final(byte: u8) -> bool {
    (0x40..=0x7e).contains(&byte)
}

/// Reports whether a complete CSI sequence is a terminal-generated response
/// rather than user input: kitty keyboard flags (`ESC[?<flags>u`), device
/// attributes (`ESC[?<... >c`), cursor position reports (`ESC[<row>;<col>R`),
/// and focus events (`ESC[I` / `ESC[O`). Plain key encodings that share a
/// final byte, such as kitty key events without the `?` marker, stay unknown.
fn is_terminal_response(bytes: &[u8]) -> bool {
    let Some(params) = bytes
        .strip_prefix(b"\x1b[")
        .and_then(|rest| rest.split_last())
    else {
        return false;
    };
    let (last, params) = params;
    let digits_and_semicolons = |slice: &[u8]| {
        !slice.is_empty()
            && slice
                .iter()
                .all(|byte| byte.is_ascii_digit() || *byte == b';')
    };
    match *last {
        b'u' => params.first() == Some(&b'?') && digits_and_semicolons(&params[1..]),
        b'c' => {
            matches!(params.first(), Some(b'?') | Some(b'>')) && digits_and_semicolons(&params[1..])
        }
        b'R' => params.split(|byte| *byte == b';').count() == 2 && digits_and_semicolons(params),
        b'I' | b'O' => params.is_empty(),
        b'y' => params.last() == Some(&b'$'),
        b't' => digits_and_semicolons(params) && params.contains(&b';'),
        b'm' => params.first() == Some(&b'>') && digits_and_semicolons(&params[1..]),
        _ => false,
    }
}

/// Decodes a kitty-protocol key event for one unmodified printable key, such
/// as `ESC[116u` for `t`. Modified, release, and special keys return `None`
/// and stay conservatively unknown.
fn kitty_plain_key(bytes: &[u8]) -> Option<InputAction> {
    let rest = bytes.strip_prefix(b"\x1b[")?;
    let (last, params) = rest.split_last()?;
    if *last != b'u' {
        return None;
    }
    let mut fields = params.split(|byte| *byte == b';');
    let code_field = fields.next()?;
    if code_field.is_empty() || !code_field.iter().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    if let Some(modifier_field) = fields.next() {
        if fields.next().is_some() || modifier_field != b"1" {
            return None;
        }
    }
    let value: u32 = std::str::from_utf8(code_field).ok()?.parse().ok()?;
    match value {
        9 => Some(InputAction::Tab),
        32 => Some(InputAction::Space),
        13 => Some(InputAction::Enter),
        127 => Some(InputAction::Backspace),
        33..=126 => Some(InputAction::Insert(char::from_u32(value)?)),
        _ => None,
    }
}

fn event(bytes: Vec<u8>, action: InputAction) -> InputEvent {
    InputEvent { bytes, action }
}

#[cfg(unix)]
/// Polls and reads a bounded batch from host stdin.
pub(super) fn poll_input() -> Result<InputPoll, Error> {
    use std::io;

    loop {
        let mut descriptor = libc::pollfd {
            fd: libc::STDIN_FILENO,
            events: libc::POLLIN,
            revents: 0,
        };
        let poll_result = unsafe {
            // SAFETY: descriptor points to one initialized pollfd for the duration of poll.
            libc::poll(&mut descriptor, 1, 50)
        };
        if poll_result < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                return Ok(InputPoll::Timeout);
            }
            return Err(Error::operation("polling host input failed", error));
        }
        if poll_result == 0 {
            return Ok(InputPoll::Timeout);
        }
        if descriptor.revents & libc::POLLNVAL != 0 {
            return Err(Error::operation(
                "polling host input failed",
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "stdin file descriptor is invalid",
                ),
            ));
        }
        if descriptor.revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) == 0 {
            continue;
        }

        let mut bytes = [0u8; 256];
        let read_count = unsafe {
            // SAFETY: bytes is a writable 256-byte buffer and STDIN_FILENO is the polled descriptor.
            libc::read(libc::STDIN_FILENO, bytes.as_mut_ptr().cast(), bytes.len())
        };
        if read_count == 0 {
            return Ok(InputPoll::Closed);
        }
        if read_count < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                return Ok(InputPoll::Timeout);
            }
            if error.kind() == io::ErrorKind::WouldBlock {
                continue;
            }
            return Err(Error::operation("reading host input failed", error));
        }
        return Ok(InputPoll::Bytes(bytes[..read_count as usize].to_vec()));
    }
}

#[cfg(not(unix))]
pub(super) fn poll_input() -> Result<InputPoll, Error> {
    Err(Error::UnsupportedPlatform {
        operation: "interactive host input polling",
    })
}

#[cfg(test)]
mod tests {
    use super::{InputAction, InputParser};

    fn parse(bytes: &[u8]) -> (Vec<u8>, Vec<InputAction>) {
        let mut parser = InputParser::default();
        let mut forwarded = Vec::new();
        let mut actions = Vec::new();
        for byte in bytes {
            for event in parser.push(*byte) {
                forwarded.extend(event.bytes);
                actions.push(event.action);
            }
        }
        if let Some(event) = parser.timeout() {
            forwarded.extend(event.bytes);
            actions.push(event.action);
        }
        (forwarded, actions)
    }

    #[test]
    fn forwards_raw_bytes_once_including_invalid_and_incomplete_sequences() {
        let bytes = [b'a', 0xff, 0x1b, b'[', b'?', b'9'];
        let (forwarded, actions) = parse(&bytes);
        assert_eq!(forwarded, bytes);
        assert_eq!(
            actions,
            vec![
                InputAction::Insert('a'),
                InputAction::Unknown,
                InputAction::Unknown
            ]
        );
    }

    #[test]
    fn recognizes_only_exact_cursor_and_editing_sequences() {
        let bytes = b"\x1b[D\x1b[C\x1b[3~\x1b[H\x1b[F\x1bOH\x1bOF\x1b[1;5D";
        let (forwarded, actions) = parse(bytes);
        assert_eq!(forwarded, bytes);
        assert_eq!(
            actions,
            vec![
                InputAction::Left,
                InputAction::Right,
                InputAction::Delete,
                InputAction::Home,
                InputAction::End,
                InputAction::Home,
                InputAction::End,
                InputAction::Unknown
            ]
        );
    }

    #[test]
    fn terminal_responses_are_ignored_and_still_forwarded_once() {
        let bytes = b"\x1b[?0u\x1b[?62;4c\x1b[>4;1;2c\x1b[10;5R\x1b[I\x1b[Ok";
        let (forwarded, actions) = parse(bytes);
        assert_eq!(forwarded, bytes);
        assert_eq!(
            actions,
            vec![
                InputAction::Ignore,
                InputAction::Ignore,
                InputAction::Ignore,
                InputAction::Ignore,
                InputAction::Ignore,
                InputAction::Ignore,
                InputAction::Insert('k'),
            ]
        );

        let (_, actions) = parse(b"\x1b[116;5u\x1b[1;2R");
        assert_eq!(actions, vec![InputAction::Unknown, InputAction::Ignore]);

        let bytes = b"\x1b[?2026;2$y\x1b[8;40;160t\x1b[>4;1m\x1b]11;rgb:0000/0000/0000\x07k";
        let (forwarded, actions) = parse(bytes);
        assert_eq!(forwarded, bytes);
        assert!(actions[..actions.len() - 1]
            .iter()
            .all(|action| *action == InputAction::Ignore));
        assert_eq!(actions.last(), Some(&InputAction::Insert('k')));
    }
    #[test]
    fn classifies_plain_tab_and_unmodified_kitty_tab() {
        let bytes = b"\t\x1b[9u";
        let (forwarded, actions) = parse(bytes);
        assert_eq!(forwarded, bytes);
        assert_eq!(actions, vec![InputAction::Tab, InputAction::Tab]);
    }

    #[test]
    fn decodes_unmodified_kitty_key_events() {
        let bytes = b"\x1b[116u\x1b[32u\x1b[13u\x1b[127u\x1b[65;1u";
        let (forwarded, actions) = parse(bytes);
        assert_eq!(forwarded, bytes);
        assert_eq!(
            actions,
            vec![
                InputAction::Insert('t'),
                InputAction::Space,
                InputAction::Enter,
                InputAction::Backspace,
                InputAction::Insert('A'),
            ]
        );

        let (_, actions) = parse(b"\x1b[116;5u\x1b[116;1:3u");
        assert_eq!(actions, vec![InputAction::Unknown, InputAction::Unknown]);
    }

    #[test]
    fn forwards_ss3_and_osc_dcs_apc_pm_and_bracketed_paste() {
        let bytes = b"\x1bOA\x1b]title\x07\x1bPdata\x1b\\\x1b_payload\x1b\\\x1b^data\x1b\\\x1b[200~paste\x1b[201~z";
        let (forwarded, actions) = parse(bytes);
        assert_eq!(forwarded, bytes);
        // SS3 and bracketed paste stay unknown; control strings are terminal
        // responses or queries and never invalidate tracked input.
        assert_eq!(actions[0], InputAction::Unknown);
        assert!(actions.contains(&InputAction::Ignore));
        assert!(actions.contains(&InputAction::Unknown));
        assert_eq!(actions.last(), Some(&InputAction::Insert('z')));
    }

    #[test]
    fn timeout_flushes_escape_bytes_without_resynchronizing() {
        let mut parser = InputParser::default();
        assert!(parser.push(0x1b).is_empty());
        assert!(parser.push(b'[').is_empty());
        let event = parser.timeout().unwrap();
        assert_eq!(event.bytes, b"\x1b[");
        assert_eq!(event.action, InputAction::Unknown);
        assert_eq!(parser.push(b'x')[0].action, InputAction::Insert('x'));
    }

    #[test]
    fn bracketed_paste_terminator_survives_timeouts_at_every_split() {
        let terminator = b"\x1b[201~";

        for split in 0..=terminator.len() {
            let mut parser = InputParser::default();
            let mut forwarded = Vec::new();
            for byte in b"\x1b[200~" {
                for event in parser.push(*byte) {
                    forwarded.extend(event.bytes);
                }
            }

            for byte in &terminator[..split] {
                for event in parser.push(*byte) {
                    forwarded.extend(event.bytes);
                }
                assert!(parser.timeout().is_none());
            }
            for byte in &terminator[split..] {
                for event in parser.push(*byte) {
                    forwarded.extend(event.bytes);
                }
                assert!(parser.timeout().is_none());
            }

            assert_eq!(forwarded, b"\x1b[200~\x1b[201~");
            assert!(parser.close().is_none());
        }
    }

    #[test]
    fn bracketed_paste_prefix_flushes_on_mismatch_or_input_closure() {
        let mut parser = InputParser::default();
        let mut forwarded = Vec::new();
        for byte in b"\x1b[200~body\x1b[20" {
            for event in parser.push(*byte) {
                forwarded.extend(event.bytes);
            }
        }
        assert!(parser.timeout().is_none());
        for event in parser.push(b'x') {
            forwarded.extend(event.bytes);
        }
        assert_eq!(forwarded, b"\x1b[200~body\x1b[20x");

        let mut parser = InputParser::default();
        for byte in b"\x1b[200~body\x1b[20" {
            parser.push(*byte);
        }
        assert_eq!(parser.close().unwrap().bytes, b"\x1b[20");
    }
}
