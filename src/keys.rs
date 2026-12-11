//! Keys from the bytes a terminal sends: plain characters, and the escape sequences of the
//! arrows. Everything else that starts with ESC is dropped.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    Char(u8),
    Up,
    Down,
    Left,
    Right,
    BackTab,
    Enter,
    Tab,
    Backspace,
    ClearLine,
    Other,
}

/// Turn the bytes of one read() into keys.
pub fn parse(b: &[u8]) -> Vec<Key> {
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        i += 1;
        if c != 0x1b {
            out.push(match c {
                b'\r' | b'\n' => Key::Enter,
                b'\t' => Key::Tab,
                0x7f | 0x08 => Key::Backspace,
                0x15 => Key::ClearLine, // ^U
                c if c >= 0x20 => Key::Char(c),
                _ => Key::Other,
            });
            continue;
        }
        // ESC [ A or ESC O A; the Linux console's F1..F5 are ESC [ [ A
        if i >= b.len() || (b[i] != b'[' && b[i] != b'O') {
            out.push(Key::Other);
            continue;
        }
        i += 1;
        if i < b.len() && b[i] == b'[' {
            i += 2;
            out.push(Key::Other);
            continue;
        }
        while i < b.len() && (b[i].is_ascii_digit() || b[i] == b';') {
            i += 1;
        }
        let Some(&end) = b.get(i) else {
            out.push(Key::Other);
            break;
        };
        i += 1;
        out.push(match end {
            b'A' => Key::Up,
            b'B' => Key::Down,
            b'C' => Key::Right,
            b'D' => Key::Left,
            b'Z' => Key::BackTab,
            _ => Key::Other,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrows_and_text() {
        assert_eq!(parse(b"a\x1b[Ab\x1bOC\r"), vec![Key::Char(b'a'), Key::Up, Key::Char(b'b'), Key::Right, Key::Enter]);
    }

    #[test]
    fn modified_arrows_and_backtab() {
        assert_eq!(parse(b"\x1b[1;5D\x1b[Z"), vec![Key::Left, Key::BackTab]);
    }

    #[test]
    fn console_function_keys_are_dropped() {
        assert_eq!(parse(b"\x1b[[Ax"), vec![Key::Other, Key::Char(b'x')]);
    }

    #[test]
    fn controls() {
        assert_eq!(parse(b"\x7f\x08\x15\t\x01"), vec![Key::Backspace, Key::Backspace, Key::ClearLine, Key::Tab, Key::Other]);
    }

    #[test]
    fn cut_sequences_do_not_panic() {
        assert_eq!(parse(b"\x1b"), vec![Key::Other]);
        assert_eq!(parse(b"\x1b["), vec![Key::Other]);
        assert_eq!(parse(b"\x1b[1;"), vec![Key::Other]);
        assert_eq!(parse(b"\x1b[["), vec![Key::Other]);
    }

    #[test]
    fn utf8_bytes_are_characters() {
        assert_eq!(parse("я".as_bytes()), vec![Key::Char(0xd1), Key::Char(0x8f)]);
    }
}
