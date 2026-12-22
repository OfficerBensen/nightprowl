//! The Telnet protocol (RFC 854, 855) without any I/O: takes bytes from the server and from
//! the keyboard, and returns what to show and what to send.
//!
//! Options: the server may ECHO (RFC 857) and SUPPRESS-GO-AHEAD (858); we offer TERMINAL-TYPE
//! (1091), window size (NAWS, 1073) and SUPPRESS-GO-AHEAD; BINARY (856) either way. All
//! others are refused. We never start a negotiation, so a plain TCP service on some port
//! sees no Telnet bytes unless it sends some first.
//!
//! A server that has not offered to echo leaves that to the client, which then also sends
//! whole lines (until the server suppresses go-ahead). Once it echoes, each key goes out as
//! it is typed and nothing is shown here, which is also how servers hide a password.

use zeroize::{Zeroize, Zeroizing};

const SE: u8 = 240;
const BRK: u8 = 243;
const SB: u8 = 250;
const WILL: u8 = 251;
const WONT: u8 = 252;
const DO: u8 = 253;
const DONT: u8 = 254;
const IAC: u8 = 255;

const OPT_BINARY: u8 = 0;
const OPT_ECHO: u8 = 1;
const OPT_SGA: u8 = 3;
const OPT_TTYPE: u8 = 24;
const OPT_NAWS: u8 = 31;

const TTYPE_IS: u8 = 0;
const TTYPE_SEND: u8 = 1;
const TERMINAL_TYPE: &[u8] = b"XTERM-256COLOR";

/// Longest subnegotiation kept; the only one we read is two bytes.
const MAX_SUBNEGOTIATION: usize = 64;
/// Longest line edited here before it is sent anyway.
const MAX_LINE: usize = 4096;

const ESC: u8 = 0x1b;
const BACKSPACE: u8 = 0x08;
const DELETE: u8 = 0x7f;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum State {
    #[default]
    Data,
    Iac,
    /// After WILL, WONT, DO or DONT: the option follows.
    Option(u8),
    Sub,
    SubIac,
}

/// Which options are on, for one side of the connection.
#[derive(Default)]
struct Options {
    binary: bool,
    echo: bool,
    sga: bool,
    ttype: bool,
    naws: bool,
}

impl Options {
    fn get(&mut self, option: u8) -> Option<&mut bool> {
        match option {
            OPT_BINARY => Some(&mut self.binary),
            OPT_ECHO => Some(&mut self.echo),
            OPT_SGA => Some(&mut self.sga),
            OPT_TTYPE => Some(&mut self.ttype),
            OPT_NAWS => Some(&mut self.naws),
            _ => None,
        }
    }
}

/// What came of some bytes from the server.
#[derive(Default)]
pub struct Received {
    pub show: Vec<u8>,
    pub reply: Vec<u8>,
}

/// What came of some typed input.
#[derive(Default)]
pub struct Typed {
    pub send: Vec<u8>,
    /// Shown here, because the server does not echo.
    pub echo: Vec<u8>,
}

pub struct Telnet {
    state: State,
    sub: Vec<u8>,
    after_cr: bool,
    server: Options,
    client: Options,
    cols: u16,
    rows: u16,
    /// The line being typed, while lines are edited here.
    line: Zeroizing<Vec<u8>>,
}

fn escape(byte: u8, out: &mut Vec<u8>) {
    if byte == IAC {
        out.push(IAC);
    }
    out.push(byte);
}

impl Telnet {
    pub fn new(cols: u16, rows: u16) -> Self {
        Telnet {
            state: State::default(),
            sub: Vec::new(),
            after_cr: false,
            server: Options::default(),
            client: Options::default(),
            cols,
            rows,
            line: Zeroizing::default(),
        }
    }

    pub fn receive(&mut self, input: &[u8]) -> Received {
        let mut out = Received::default();
        for &b in input {
            match self.state {
                State::Data if b == IAC => self.state = State::Iac,
                State::Data => self.data(b, &mut out.show),
                State::Iac => {
                    self.state = State::Data;
                    match b {
                        IAC => self.data(IAC, &mut out.show),
                        WILL | WONT | DO | DONT => self.state = State::Option(b),
                        SB => {
                            self.sub.clear();
                            self.state = State::Sub;
                        }
                        // Go-ahead, NOP, data mark and the rest need nothing from a client.
                        _ => {}
                    }
                }
                State::Option(verb) => {
                    self.state = State::Data;
                    self.negotiate(verb, b, &mut out.reply);
                }
                State::Sub if b == IAC => self.state = State::SubIac,
                State::Sub => self.sub_byte(b),
                State::SubIac if b == IAC => {
                    self.sub_byte(IAC);
                    self.state = State::Sub;
                }
                // IAC SE ends it; anything else is malformed and ends it too.
                State::SubIac => {
                    self.state = State::Data;
                    if b == SE {
                        self.subnegotiation(&mut out.reply);
                    }
                }
            }
        }
        out
    }

    fn data(&mut self, b: u8, show: &mut Vec<u8>) {
        // CR NUL is a bare carriage return.
        let padding = b == 0 && self.after_cr && !self.server.binary;
        self.after_cr = b == b'\r';
        if !padding {
            show.push(b);
        }
    }

    fn sub_byte(&mut self, b: u8) {
        if self.sub.len() < MAX_SUBNEGOTIATION {
            self.sub.push(b);
        }
    }

    /// Answers a request about an option. Only a change is answered (and a request we
    /// refuse), so two sides that agree never go on confirming it to each other.
    fn negotiate(&mut self, verb: u8, option: u8, reply: &mut Vec<u8>) {
        let (side, allowed, yes, no) = match verb {
            WILL | WONT => (
                &mut self.server,
                matches!(option, OPT_BINARY | OPT_ECHO | OPT_SGA),
                DO,
                DONT,
            ),
            _ => (
                &mut self.client,
                matches!(option, OPT_BINARY | OPT_SGA | OPT_TTYPE | OPT_NAWS),
                WILL,
                WONT,
            ),
        };
        let enable = matches!(verb, WILL | DO);
        let Some(on) = side.get(option).filter(|_| allowed) else {
            if enable {
                reply.extend([IAC, no, option]);
            }
            return;
        };
        if *on == enable {
            return;
        }
        *on = enable;
        reply.extend([IAC, if enable { yes } else { no }, option]);
        if enable && verb == DO && option == OPT_NAWS {
            self.window_size(reply);
        }
    }

    fn subnegotiation(&self, reply: &mut Vec<u8>) {
        if self.client.ttype && self.sub == [OPT_TTYPE, TTYPE_SEND] {
            reply.extend([IAC, SB, OPT_TTYPE, TTYPE_IS]);
            reply.extend(TERMINAL_TYPE);
            reply.extend([IAC, SE]);
        }
    }

    fn window_size(&self, out: &mut Vec<u8>) {
        out.extend([IAC, SB, OPT_NAWS]);
        for b in self
            .cols
            .to_be_bytes()
            .into_iter()
            .chain(self.rows.to_be_bytes())
        {
            escape(b, out);
        }
        out.extend([IAC, SE]);
    }

    /// The terminal changed size; returns what to send (nothing if the server never asked).
    pub fn resize(&mut self, cols: u16, rows: u16) -> Vec<u8> {
        let changed = (self.cols, self.rows) != (cols, rows);
        (self.cols, self.rows) = (cols, rows);
        let mut out = Vec::new();
        if changed && self.client.naws {
            self.window_size(&mut out);
        }
        out
    }

    pub fn send_break(&self) -> Vec<u8> {
        vec![IAC, BRK]
    }

    pub fn typed(&mut self, input: &[u8]) -> Typed {
        let mut out = Typed::default();
        // Escape sequences (arrow keys, answers to terminal queries) are not line text.
        let editing = !self.server.echo && !self.server.sga && input.first() != Some(&ESC);
        if !editing {
            self.flush_line(&mut out.send);
            for &b in input {
                match b {
                    b'\r' if !self.client.binary => out.send.extend(b"\r\0"),
                    _ => escape(b, &mut out.send),
                }
            }
            if !self.server.echo && input.first() != Some(&ESC) {
                for &b in input {
                    match b {
                        b'\r' => out.echo.extend(b"\r\n"),
                        b if b >= b' ' && b != DELETE => out.echo.push(b),
                        _ => {}
                    }
                }
            }
            return out;
        }
        for &b in input {
            match b {
                b'\r' | b'\n' => {
                    self.flush_line(&mut out.send);
                    out.send.extend(b"\r\n");
                    out.echo.extend(b"\r\n");
                }
                BACKSPACE | DELETE => {
                    // One character, which may be several UTF-8 bytes.
                    while self.line.pop().is_some_and(|last| {
                        let continuation = last & 0xc0 == 0x80;
                        if !continuation {
                            out.echo.extend(b"\x08 \x08");
                        }
                        continuation
                    }) {}
                }
                // Ctrl+C and the like go out at once, after what was typed before them.
                b if b < b' ' && b != b'\t' => {
                    self.flush_line(&mut out.send);
                    out.send.push(b);
                }
                _ => {
                    self.line.push(b);
                    out.echo.push(b);
                    if self.line.len() >= MAX_LINE {
                        self.flush_line(&mut out.send);
                    }
                }
            }
        }
        out
    }

    fn flush_line(&mut self, out: &mut Vec<u8>) {
        for &b in self.line.iter() {
            escape(b, out);
        }
        self.line.zeroize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn telnet() -> Telnet {
        Telnet::new(80, 24)
    }

    /// A server that echoes and suppresses go-ahead, as login servers do.
    fn echoing() -> Telnet {
        let mut t = telnet();
        t.receive(&[IAC, WILL, OPT_ECHO, IAC, WILL, OPT_SGA]);
        t
    }

    #[test]
    fn answers_options_once_and_refuses_the_rest() {
        let mut t = telnet();
        let offer = [IAC, WILL, OPT_ECHO, IAC, WILL, OPT_SGA, IAC, DO, OPT_TTYPE];
        assert_eq!(
            t.receive(&offer).reply,
            [IAC, DO, OPT_ECHO, IAC, DO, OPT_SGA, IAC, WILL, OPT_TTYPE]
        );
        // Repeating what is already agreed gets no answer: no negotiation loops.
        assert!(t.receive(&offer).reply.is_empty());
        // We do not echo for the server, and know nothing about option 39.
        assert_eq!(
            t.receive(&[IAC, DO, OPT_ECHO, IAC, DO, 39, IAC, WILL, 39])
                .reply,
            [IAC, WONT, OPT_ECHO, IAC, WONT, 39, IAC, DONT, 39]
        );
        assert!(t.receive(&[IAC, WONT, 39, IAC, DONT, 39]).reply.is_empty());
        assert_eq!(
            t.receive(&[IAC, WONT, OPT_ECHO]).reply,
            [IAC, DONT, OPT_ECHO]
        );
    }

    #[test]
    fn sends_terminal_type_and_window_size() {
        let mut t = telnet();
        assert!(t.resize(100, 30).is_empty(), "not asked for yet");
        assert_eq!(
            t.receive(&[IAC, DO, OPT_NAWS]).reply,
            [
                IAC, WILL, OPT_NAWS, IAC, SB, OPT_NAWS, 0, 100, 0, 30, IAC, SE
            ]
        );
        // 255 is escaped inside the size.
        assert_eq!(
            t.resize(255, 30),
            [IAC, SB, OPT_NAWS, 0, IAC, IAC, 0, 30, IAC, SE]
        );
        assert!(t.resize(255, 30).is_empty());

        let ask = [IAC, SB, OPT_TTYPE, TTYPE_SEND, IAC, SE];
        assert!(t.receive(&ask).reply.is_empty(), "not negotiated");
        t.receive(&[IAC, DO, OPT_TTYPE]);
        let mut want = vec![IAC, SB, OPT_TTYPE, TTYPE_IS];
        want.extend(TERMINAL_TYPE);
        want.extend([IAC, SE]);
        assert_eq!(t.receive(&ask).reply, want);
    }

    #[test]
    fn output_is_the_same_however_it_is_split() {
        let stream = [
            b"a\r\0b\r\n".as_slice(),
            &[IAC, IAC, IAC, 241, IAC, SB, 39, 1, IAC, IAC, 2, IAC, SE],
            &[IAC, WILL, OPT_ECHO],
            b"c",
        ]
        .concat();
        let want = b"a\rb\r\n\xffc";
        assert_eq!(telnet().receive(&stream).show, want);
        let mut t = telnet();
        let (mut show, mut reply) = (Vec::new(), Vec::new());
        for b in &stream {
            let r = t.receive(&[*b]);
            show.extend(r.show);
            reply.extend(r.reply);
        }
        assert_eq!(show, want);
        assert_eq!(reply, [IAC, DO, OPT_ECHO]);
    }

    #[test]
    fn an_endless_subnegotiation_is_not_kept() {
        let mut t = telnet();
        t.receive(&[IAC, SB]);
        t.receive(&vec![7; 100_000]);
        assert_eq!(t.sub.len(), MAX_SUBNEGOTIATION);
        assert!(t.receive(&[IAC, SE]).reply.is_empty());
        assert_eq!(t.receive(b"ok").show, b"ok");
    }

    #[test]
    fn keys_go_out_at_once_when_the_server_echoes() {
        let mut t = echoing();
        let r = t.typed(b"ls\r");
        assert_eq!(r.send, b"ls\r\0");
        assert!(r.echo.is_empty());
        assert_eq!(t.typed(&[DELETE]).send, [DELETE]);
        assert_eq!(t.typed(b"\x1b[A").send, b"\x1b[A");
        assert_eq!(t.typed(&[0xff]).send, [IAC, IAC]);
        t.receive(&[IAC, DO, OPT_BINARY]);
        assert_eq!(t.typed(b"\r").send, b"\r");
    }

    #[test]
    fn lines_are_edited_here_when_the_server_does_not_echo() {
        let mut t = telnet();
        let r = t.typed("hé".as_bytes());
        assert!(r.send.is_empty());
        assert_eq!(r.echo, "hé".as_bytes());
        // Removes both bytes of the é, and stops at the start of the line.
        assert_eq!(t.typed(&[DELETE]).echo, b"\x08 \x08");
        assert_eq!(t.typed(b"\x7f\x7f").echo, b"\x08 \x08");
        t.typed(b"help");
        let r = t.typed(b"\r");
        assert_eq!(r.send, b"help\r\n");
        assert_eq!(r.echo, b"\r\n");
        t.typed(b"ab");
        assert_eq!(t.typed(&[3]).send, b"ab\x03");
        assert!(t.line.is_empty());
    }

    #[test]
    fn a_password_is_not_shown_once_the_server_echoes() {
        let mut t = telnet();
        t.typed(b"half");
        t.receive(&[IAC, WILL, OPT_ECHO]);
        let r = t.typed(b"secret");
        assert_eq!(r.send, b"halfsecret");
        assert!(r.echo.is_empty());
    }
}
