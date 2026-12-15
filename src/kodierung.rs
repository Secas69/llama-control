//! Texte und Bytes fuer Adressen, JSON und Pruefsummen umschreiben.

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn base64(d: &[u8]) -> String {
    const Z: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut aus = String::with_capacity(d.len().div_ceil(3) * 4);
    for c in d.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        aus.push(Z[(n >> 18) as usize & 63] as char);
        aus.push(Z[(n >> 12) as usize & 63] as char);
        aus.push(if c.len() > 1 { Z[(n >> 6) as usize & 63] as char } else { '=' });
        aus.push(if c.len() > 2 { Z[n as usize & 63] as char } else { '=' });
    }
    aus
}

/// Text als Teil einer Adresse: „a b“ wird zu „a%20b“
pub fn url_kodieren(s: &str) -> String {
    let mut aus = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            aus.push(b as char);
        } else {
            aus.push_str(&format!("%{b:02X}"));
        }
    }
    aus
}

/// Umkehrung, auch „+“ als Leerzeichen; Ungueltiges bleibt stehen
pub fn url_dekodieren(s: &str) -> String {
    let b = s.as_bytes();
    let mut aus = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let zeichen = b.get(i + 1..i + 3).filter(|_| b[i] == b'%');
        match zeichen.and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(x) => {
                aus.push(x);
                i += 3;
            }
            None => {
                aus.push(if b[i] == b'+' { b' ' } else { b[i] });
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&aus).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_und_hex() {
        for (roh, soll) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg==")] {
            assert_eq!(base64(roh.as_bytes()), soll);
        }
        assert_eq!(hex(&[0, 171]), "00ab");
    }

    #[test]
    fn adressen_hin_und_zurueck() {
        assert_eq!(url_kodieren("a b/ü.png"), "a%20b%2F%C3%BC.png");
        assert_eq!(url_dekodieren("a%20b%2F%C3%BC.png"), "a b/ü.png");
        assert_eq!(url_dekodieren("a+b%20c%C3%BC"), "a b cü");
        for ungueltig in ["100%", "%4", "%zz", ""] {
            assert_eq!(url_dekodieren(ungueltig), ungueltig);
        }
    }
}
